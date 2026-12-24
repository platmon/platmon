//! The GPU and the NPU on Windows. The GPU is the first hardware display adapter, in D3DKMTEnumAdapters2's
//! order; the NPU is the first compute-only adapter (MCDM), which only D3DKMTEnumAdapters3 lists. For
//! either, usage is Task Manager's: its busiest engine's "Utilization Percentage" (PDH "GPU Engine", by
//! the counter's English name), the processes' shares of one engine added up, an average since the last
//! collection; freq and max_freq are its 3D engine's (else its first engine's) clocks from the node
//! performance data (D3DKMT_NODE_PERFDATA), where the driver reports them. A GPU's memory is its dedicated
//! memory, as in Task Manager: in use (PDH "GPU Adapter Memory", "Dedicated Usage") and the whole
//! (D3DKMT_SEGMENTSIZEINFO); an integrated GPU's is the part the firmware reserved for it.
use super::temperature::{adapters, query, until_nul, SOFTWARE_DEVICE};
use crate::json::{round_to, Value};
use crate::metadata::{clock, source, Group, Slot};
use windows_sys::Wdk::Graphics::Direct3D::{D3DKMTCloseAdapter, D3DKMTEnumAdapters3, D3DKMT_ADAPTERINFO,
                                           D3DKMT_ADAPTERREGISTRYINFO, D3DKMT_ADAPTERTYPE, D3DKMT_CLOSEADAPTER,
                                           D3DKMT_DRIVER_DESCRIPTION, D3DKMT_ENUMADAPTERS3, D3DKMT_NODEMETADATA,
                                           D3DKMT_NODE_PERFDATA, D3DKMT_SEGMENTSIZEINFO, DXGK_ENGINE_TYPE_3D, KMTQAITYPE_ADAPTERREGISTRYINFO,
                                           KMTQAITYPE_ADAPTERTYPE, KMTQAITYPE_DRIVER_DESCRIPTION, KMTQAITYPE_GETSEGMENTSIZE,
                                           KMTQAITYPE_NODEMETADATA, KMTQAITYPE_NODEPERFDATA};
use windows_sys::Win32::Foundation::{STATUS_ACCESS_DENIED, STATUS_INVALID_PARAMETER, STATUS_NOT_IMPLEMENTED,
                                     STATUS_NOT_SUPPORTED};
use windows_sys::Win32::System::Performance::{PdhAddEnglishCounterW, PdhCloseQuery, PdhCollectQueryData,
                                              PdhGetFormattedCounterArrayW, PdhOpenQueryW, PDH_CSTATUS_NEW_DATA,
                                              PDH_CSTATUS_NO_COUNTER, PDH_CSTATUS_NO_OBJECT, PDH_CSTATUS_VALID_DATA,
                                              PDH_FMT_COUNTERVALUE_ITEM_W, PDH_FMT_DOUBLE, PDH_HCOUNTER, PDH_HQUERY,
                                              PDH_MORE_DATA};

const COUNTER: &str = "\\GPU Engine(*)\\Utilization Percentage";
const MEMORY: &str = "\\GPU Adapter Memory(*)\\Dedicated Usage";
/// PDH_FMT_NOCAP100 (pdh.h): the shares of one engine are added up before they are capped.
const NOCAP100: u32 = 0x8000;
/// The engines an adapter's node ordinals are tried up to.
const MAX_NODES: u32 = 64;
/// D3DKMT_ADAPTERTYPE's ComputeOnly bit: an adapter with no display or 3D, as an NPU (MCDM).
const COMPUTE_ONLY: u32 = 1 << 11;
/// D3DKMT_ADAPTERTYPE's RenderSupported and IndirectDisplayDevice bits: a virtual display is no GPU of its own.
const RENDER: u32 = 1;
const INDIRECT_DISPLAY: u32 = 1 << 6;
/// D3DKMT_ENUMADAPTERS_FILTER's IncludeComputeOnly bit.
const INCLUDE_COMPUTE_ONLY: u64 = 1;

type Shares = Result<Vec<(String, f64)>, (&'static str, String)>;

/// One reading of the engines' shares for every adapter, taken once per collection.
pub struct Engines {
    items: Shares,
    /// "GPU Adapter Memory" instances: (name, bytes of dedicated memory in use)
    memory: Shares,
    span: Option<(i64, i64)>,
}

/// PDH's open query, or why it could not be opened.
pub struct Gpu {
    pdh: Result<(PDH_HQUERY, PDH_HCOUNTER), (&'static str, String)>,
    /// the memory counter of the same query, or why there is none
    memory: Result<PDH_HCOUNTER, (&'static str, String)>,
    /// the adapters (LUID tags) that have reported their clocks at least once
    clocked: Vec<String>,
}

// the query's handles may be used from any thread, one at a time
unsafe impl Send for Gpu {}

impl Drop for Gpu {
    fn drop(&mut self) {
        if let Ok((q, _)) = self.pdh {
            unsafe { PdhCloseQuery(q) };
        }
    }
}

fn pdh_reason(status: u32) -> &'static str {
    if status == PDH_CSTATUS_NO_OBJECT || status == PDH_CSTATUS_NO_COUNTER { "not_exposed" } else { "io_error" }
}

fn adapters_reason(g: &mut Group, call: &str, status: i32) {
    let reason = if status == STATUS_ACCESS_DENIED { "permission_denied" } else { "io_error" };
    g.note("adapters", reason, Some(format!("{}: NTSTATUS {:#x}", call, status)));
}

/// The open handles of the display and compute-only adapters, which the caller closes.
fn all_adapters() -> Result<Vec<D3DKMT_ADAPTERINFO>, i32> {
    let mut e = D3DKMT_ENUMADAPTERS3::default();
    e.Filter.Value = INCLUDE_COMPUTE_ONLY;
    let status = unsafe { D3DKMTEnumAdapters3(&mut e) }; // the count only
    if status < 0 {
        return Err(status);
    }
    let mut list = vec![D3DKMT_ADAPTERINFO::default(); e.NumAdapters as usize];
    e.pAdapters = list.as_mut_ptr();
    let status = unsafe { D3DKMTEnumAdapters3(&mut e) };
    if status < 0 {
        return Err(status);
    }
    list.truncate(e.NumAdapters as usize);
    Ok(list)
}

fn close(list: &[D3DKMT_ADAPTERINFO]) {
    for a in list {
        unsafe { D3DKMTCloseAdapter(&D3DKMT_CLOSEADAPTER { hAdapter: a.hAdapter }) };
    }
}

/// The adapter's D3DKMT_ADAPTERTYPE bits, 0 where it does not say.
fn kind(adapter: u32) -> u32 {
    let mut kind = D3DKMT_ADAPTERTYPE::default();
    if query(adapter, KMTQAITYPE_ADAPTERTYPE, &mut kind) >= 0 { unsafe { kind.Anonymous.Value } } else { 0 }
}

fn d3dkmt_reason(status: i32) -> &'static str {
    match status {
        STATUS_INVALID_PARAMETER | STATUS_NOT_SUPPORTED | STATUS_NOT_IMPLEMENTED => "not_exposed",
        STATUS_ACCESS_DENIED => "permission_denied",
        _ => "io_error",
    }
}

/// The "luid_0x…_0x…" an engine instance of the adapter with this LUID names.
fn luid_tag(high: i32, low: u32) -> String {
    format!("luid_0x{:08X}_0x{:08X}", high as u32, low)
}

/// Task Manager's usage from "GPU Engine" instances (name, %): for the adapter tagged luid, each engine's
/// ("phys_P_eng_E") shares added up, the busiest engine's, at most 100; None if the adapter has none.
pub fn busiest(items: &[(String, f64)], luid: &str) -> Option<f64> {
    let mut engines: Vec<(&str, f64)> = Vec::new();
    for (name, share) in items {
        let Some(rest) = name.split_once(luid).map(|(_, r)| r) else { continue };
        let engine = rest.split_once("_engtype_").map_or(rest, |(e, _)| e);
        match engines.iter_mut().find(|(e, _)| *e == engine) {
            Some(slot) => slot.1 += share,
            None => engines.push((engine, *share)),
        }
    }
    engines.iter().map(|(_, s)| *s).reduce(f64::max).map(|s| round_to(s.clamp(0.0, 100.0), 1))
}

/// The dedicated memory in use (bytes) of the adapter tagged luid, its physical adapters' added up; None
/// where the counter has no such adapter.
fn memory_used(items: &[(String, f64)], luid: &str) -> Option<i64> {
    items.iter().filter(|(name, _)| name.contains(luid)).map(|(_, bytes)| *bytes as i64).reduce(|a, b| a + b)
}

impl Gpu {
    /// Opens the query and takes its first reading, so the first collection has an average.
    pub fn new() -> Gpu {
        let mut q: PDH_HQUERY = std::ptr::null_mut();
        let mut c: PDH_HCOUNTER = std::ptr::null_mut();
        let mut memory = Err(("not_exposed", MEMORY.to_string()));
        let status = unsafe { PdhOpenQueryW(std::ptr::null(), 0, &mut q) };
        let pdh = if status != 0 {
            Err((pdh_reason(status), format!("PdhOpenQueryW: {:#x}", status)))
        } else {
            let path: Vec<u16> = COUNTER.encode_utf16().chain(Some(0)).collect();
            match unsafe { PdhAddEnglishCounterW(q, path.as_ptr(), 0, &mut c) } {
                0 => {
                    let path: Vec<u16> = MEMORY.encode_utf16().chain(Some(0)).collect();
                    let mut m: PDH_HCOUNTER = std::ptr::null_mut();
                    memory = match unsafe { PdhAddEnglishCounterW(q, path.as_ptr(), 0, &mut m) } {
                        0 => Ok(m),
                        status => Err((pdh_reason(status), format!("{}: {:#x}", MEMORY, status))),
                    };
                    unsafe { PdhCollectQueryData(q) };
                    Ok((q, c))
                }
                status => {
                    unsafe { PdhCloseQuery(q) };
                    Err((pdh_reason(status), format!("{}: {:#x}", COUNTER, status)))
                }
            }
        };
        Gpu { pdh, memory, clocked: Vec::new() }
    }

    /// A new reading of the query's counters, then the engine instances' shares and the adapters' memory.
    fn shares(&self) -> (Shares, Shares) {
        let (q, engines) = match &self.pdh {
            Ok(p) => p,
            Err(e) => return (Err(e.clone()), Err(e.clone())),
        };
        match unsafe { PdhCollectQueryData(*q) } {
            0 => {}
            s => {
                let e = (pdh_reason(s), format!("PdhCollectQueryData: {:#x}", s));
                return (Err(e.clone()), Err(e));
            }
        }
        (Self::values(*engines, COUNTER), self.memory.clone().and_then(|m| Self::values(m, MEMORY)))
    }

    /// The counter's instances with a current value: [(instance name, value)].
    fn values(counter: PDH_HCOUNTER, path: &str) -> Shares {
        let mut buf: Vec<u64> = Vec::new();
        for _ in 0..4 { // more instances can appear between the size and the read
            let (mut size, mut count) = ((buf.len() * 8) as u32, 0u32);
            let status = unsafe { PdhGetFormattedCounterArrayW(counter, PDH_FMT_DOUBLE | NOCAP100, &mut size, &mut count,
                                                               buf.as_mut_ptr().cast()) };
            if status == PDH_MORE_DATA {
                buf.resize((size as usize).div_ceil(8), 0);
                continue;
            }
            if status != 0 {
                return Err((pdh_reason(status), format!("{}: {:#x}", path, status)));
            }
            let items = unsafe { std::slice::from_raw_parts(buf.as_ptr().cast::<PDH_FMT_COUNTERVALUE_ITEM_W>(), count as usize) };
            return Ok(items.iter().filter(|i| [PDH_CSTATUS_VALID_DATA, PDH_CSTATUS_NEW_DATA].contains(&i.FmtValue.CStatus))
                .filter(|i| !i.szName.is_null())
                .map(|i| unsafe {
                    let n = (0..).take_while(|k| *i.szName.add(*k) != 0).count();
                    (String::from_utf16_lossy(std::slice::from_raw_parts(i.szName, n)), i.FmtValue.Anonymous.doubleValue)
                }).collect());
        }
        Err(("io_error", format!("{}: {:#x}", path, PDH_MORE_DATA)))
    }

    /// The engines' shares now, for sample and npu.
    pub fn read(&self) -> Engines {
        let start = clock();
        let (items, memory) = self.shares();
        let span = Some((start, clock()));
        Engines { items, memory, span }
    }

    /// The gpu entry ({usage, freq, max_freq, driver, provider, memory_used, memory_total}) of the first
    /// hardware adapter, None without one; and, where there are several GPUs, every one's, the first one first.
    pub fn sample(&mut self, g: &mut Group, engines: &Engines) -> (Option<Value>, Vec<Value>) {
        let list = match adapters() {
            Ok(list) => list,
            Err(status) => {
                adapters_reason(g, "D3DKMTEnumAdapters2", status);
                return (None, Vec::new());
            }
        };
        let mut all: Vec<Value> = Vec::new();
        for a in &list {
            let kind = kind(a.hAdapter);
            if kind & SOFTWARE_DEVICE != 0 {
                continue;
            }
            if all.is_empty() {
                all.push(self.gpu(g, a, engines));
            } else if kind & (RENDER | INDIRECT_DISPLAY) == RENDER {
                let mut own = Group::new(&g.name, false);
                all.push(self.gpu(&mut own, a, engines));
                g.merge(&own);
                g.values += own.values;
            }
        }
        close(&list);
        if all.is_empty() {
            g.note("gpu", "not_detected", None);
        }
        (all.first().cloned(), if all.len() > 1 { all } else { Vec::new() })
    }

    /// An adapter's entry with its memory.
    fn gpu(&mut self, g: &mut Group, a: &D3DKMT_ADAPTERINFO, engines: &Engines) -> Value {
        let mut v = self.entry(g, a, engines);
        let luid = luid_tag(a.AdapterLuid.HighPart, a.AdapterLuid.LowPart);
        let mut size = D3DKMT_SEGMENTSIZEINFO::default();
        let start = clock();
        let status = query(a.hAdapter, KMTQAITYPE_GETSEGMENTSIZE, &mut size);
        let span = Some((start, clock()));
        let total = match status {
            s if s >= 0 && size.DedicatedVideoMemorySize > 0 => Some(size.DedicatedVideoMemorySize as i64),
            s if s >= 0 => { g.note("memory_total", "not_exposed", None); None } // no memory of its own
            s => { g.note("memory_total", d3dkmt_reason(s), Some(format!("segment size: NTSTATUS {:#x}", s))); None }
        };
        let used = match &engines.memory {
            Ok(items) => {
                let used = memory_used(items, &luid);
                if used.is_none() { g.note("memory_used", "not_exposed", None); }
                used
            }
            Err((reason, detail)) => { g.note("memory_used", reason, Some(detail.clone())); None }
        };
        for (key, value, provider, attr, span) in [("memory_used", used, "pdh", "Dedicated Usage", engines.span),
                                                   ("memory_total", total, "d3dkmt", "DedicatedVideoMemorySize", span)] {
            g.sensor(Slot::Key(key.into()), Some(source(provider, "byte", "device_channel",
                vec![("adapter", luid.as_str().into()), ("attr", attr.into())])), value.and(span));
            v.set(key, value.map(|b| g.got(b)).into());
        }
        v
    }

    /// The npu entry, the gpu's fields for the first compute-only hardware adapter; None without one.
    pub fn npu(&mut self, g: &mut Group, engines: &Engines) -> Option<Value> {
        let list = match all_adapters() {
            Ok(list) => list,
            Err(status) => {
                adapters_reason(g, "D3DKMTEnumAdapters3", status);
                return None;
            }
        };
        let out = list.iter().find(|a| kind(a.hAdapter) & (COMPUTE_ONLY | SOFTWARE_DEVICE) == COMPUTE_ONLY)
            .map(|a| self.entry(g, a, engines));
        close(&list);
        if out.is_none() {
            g.note("npu", "not_detected", None);
        }
        out
    }

    fn entry(&mut self, g: &mut Group, a: &D3DKMT_ADAPTERINFO, engines: &Engines) -> Value {
        let mut info = D3DKMT_ADAPTERREGISTRYINFO::default();
        let mut name = if query(a.hAdapter, KMTQAITYPE_ADAPTERREGISTRYINFO, &mut info) >= 0 { until_nul(&info.AdapterString) } else { String::new() };
        if name.is_empty() { // a compute-only adapter has no registry info, only its driver's description
            let mut d = D3DKMT_DRIVER_DESCRIPTION::default();
            if query(a.hAdapter, KMTQAITYPE_DRIVER_DESCRIPTION, &mut d) >= 0 {
                name = until_nul(&d.DriverDescription);
            }
        }
        let luid = luid_tag(a.AdapterLuid.HighPart, a.AdapterLuid.LowPart);

        let usage = match &engines.items {
            Ok(items) => busiest(items, &luid).or(Some(0.0)), // no engine with work: idle
            Err((reason, detail)) => { g.note("usage", reason, Some(detail.clone())); None }
        };
        g.sensor(Slot::Key("usage".into()), Some(source("pdh", "percent", "device_channel",
            vec![("adapter", luid.as_str().into()), ("attr", "Utilization Percentage".into())])), usage.and(engines.span));
        let usage = usage.map(|u| g.got(u));

        // the 3D engine's node, else node 0
        let mut ordinal = 0u32;
        for n in 0..MAX_NODES {
            let mut meta = D3DKMT_NODEMETADATA { NodeOrdinalAndAdapterIndex: n, ..Default::default() };
            if query(a.hAdapter, KMTQAITYPE_NODEMETADATA, &mut meta) < 0 {
                break;
            }
            if { meta.NodeData.EngineType } == DXGK_ENGINE_TYPE_3D {
                ordinal = n;
                break;
            }
        }
        let mut perf = D3DKMT_NODE_PERFDATA { NodeOrdinal: ordinal, PhysicalAdapterIndex: 0, ..Default::default() };
        let start = clock();
        let status = query(a.hAdapter, KMTQAITYPE_NODEPERFDATA, &mut perf);
        let span = Some((start, clock()));
        // both 0: no clocks from this driver, or none at this moment (Intel's while the GPU sleeps)
        let clocks = match status {
            s if s >= 0 && perf.MaxFrequency > 0 => {
                if !self.clocked.contains(&luid) {
                    self.clocked.push(luid.clone());
                }
                Some((perf.Frequency as i64, perf.MaxFrequency as i64))
            }
            s if s >= 0 => {
                g.note("freq", if self.clocked.contains(&luid) { "no_data" } else { "not_exposed" }, None);
                None
            }
            s => {
                let reason = d3dkmt_reason(s);
                g.note("freq", reason, (reason == "io_error").then(|| format!("node performance data: NTSTATUS {:#x}", s)));
                None
            }
        };
        for (key, attr) in [("freq", "Frequency"), ("max_freq", "MaxFrequency")] {
            g.sensor(Slot::Key(key.into()), Some(source("d3dkmt", "hertz", "device_channel",
                vec![("adapter", luid.as_str().into()), ("node", (ordinal as i64).into()), ("attr", attr.into())])),
                clocks.and(span));
        }
        let (freq, max_freq) = match clocks {
            Some((f, m)) => (Some(g.got(f)), Some(g.got(m))),
            None => (None, None),
        };
        let mut v = Value::obj();
        v.set("usage", usage.into());
        v.set("freq", freq.into());
        v.set("max_freq", max_freq.into());
        v.set("driver", (!name.is_empty()).then_some(name).into());
        v.set("provider", "pdh_gpu_engine".into());
        v
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn memory_is_the_adapters_own() {
        let items: Vec<(String, f64)> = [("luid_0x00000000_0x00015BDA_phys_0", 1024.0), ("luid_0x00000000_0x00015BDA_phys_1", 512.0),
                                         ("luid_0x00000000_0x0000AAAA_phys_0", 4096.0)].iter().map(|(n, v)| (n.to_string(), *v)).collect();
        assert_eq!(memory_used(&items, &luid_tag(0, 0x15BDA)), Some(1536));
        assert_eq!(memory_used(&items, &luid_tag(0, 0xBBBB)), None);
    }

    #[test]
    fn busiest_adds_up_one_engines_processes_and_takes_the_busiest_engine() {
        let tag = luid_tag(0, 0x15BDA);
        assert_eq!(tag, "luid_0x00000000_0x00015BDA");
        let items: Vec<(String, f64)> = [
            ("pid_1_luid_0x00000000_0x00015BDA_phys_0_eng_0_engtype_3D", 20.0),
            ("pid_2_luid_0x00000000_0x00015BDA_phys_0_eng_0_engtype_3D", 15.5),
            ("pid_1_luid_0x00000000_0x00015BDA_phys_0_eng_3_engtype_VideoDecode", 30.0),
            ("pid_3_luid_0x00000000_0x0000AAAA_phys_0_eng_0_engtype_3D", 99.0), // another adapter
        ].iter().map(|(n, v)| (n.to_string(), *v)).collect();
        assert_eq!(busiest(&items, &tag), Some(35.5));
        assert_eq!(busiest(&items, &luid_tag(0, 0xBBBB)), None);
        let over = vec![("pid_1_luid_0x00000000_0x00015BDA_phys_0_eng_0_engtype_3D".to_string(), 70.0),
                        ("pid_2_luid_0x00000000_0x00015BDA_phys_0_eng_0_engtype_3D".to_string(), 40.0)];
        assert_eq!(busiest(&over, &tag), Some(100.0));
    }
}
