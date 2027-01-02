//! The tray icon on Windows: Shell_NotifyIconW with platmon's icon (icon.rs) at the small-icon size, the system's
//! stock icons only if it cannot be made, owned by a hidden window. Not a
//! message-only window (HWND_MESSAGE): those never get broadcasts, and TaskbarCreated (Explorer restarted, or
//! started after the tray at login) is one; the icon is added again then. A left click or Enter opens platmon in the
//! interface the user selected, the web page (the default) or the command in a terminal. A right click shows the
//! menu: open, select the interface (kept in the user's registry), check for a newer release (update.rs), and Exit,
//! which stops this device's installed service too. --autostart writes the user's Run value (the MSI's machine-wide one is separate). One tray per host and
//! session: a new one takes the place of the one running (the installer starts the version it installed).
use crate::{Level, Shown, TIP_UNITS};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicUsize, Ordering};
use std::sync::{Mutex, OnceLock};
use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows_sys::Win32::Graphics::Gdi::{CreateBitmap, CreateDIBSection, DeleteObject, BITMAPINFO, BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS};
use windows_sys::Win32::System::Console::{AttachConsole, GetStdHandle, ATTACH_PARENT_PROCESS, STD_ERROR_HANDLE, STD_OUTPUT_HANDLE};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::Recovery::{RegisterApplicationRestart, RESTART_NO_CRASH, RESTART_NO_HANG, RESTART_NO_REBOOT};
use windows_sys::Win32::System::Registry::{RegDeleteKeyValueW, RegGetValueW, RegSetKeyValueW, HKEY_CURRENT_USER, REG_SZ, RRF_RT_REG_SZ};
use windows_sys::Win32::System::Services::{CloseServiceHandle, OpenSCManagerW, OpenServiceW, QueryServiceStatus, SC_MANAGER_CONNECT,
                                            SERVICE_QUERY_STATUS, SERVICE_STATUS, SERVICE_STOPPED, SERVICE_STOP_PENDING};
use windows_sys::Win32::System::SystemInformation::GetSystemDirectoryW;
use windows_sys::Win32::System::Threading::{CreateMutexW, ReleaseMutex, WaitForSingleObject};
use windows_sys::Win32::UI::Shell::{ShellExecuteW, Shell_NotifyIconW, NIF_ICON, NIF_MESSAGE, NIF_SHOWTIP, NIF_TIP, NIM_ADD, NIM_DELETE,
                                    NIM_MODIFY, NIM_SETVERSION, NIN_SELECT, NOTIFYICONDATAW, NOTIFYICON_VERSION_4};
use windows_sys::Win32::UI::WindowsAndMessaging::{AppendMenuW, CreateIconIndirect, CreatePopupMenu, CreateWindowExW, DefWindowProcW,
                                                  DestroyMenu, DestroyWindow, DispatchMessageW, FindWindowW, GetCursorPos, GetMessageW,
                                                  GetSystemMetrics, IsWindow, LoadIconW, MessageBoxW, PostMessageW, PostQuitMessage,
                                                  RegisterClassExW, RegisterWindowMessageW, SetForegroundWindow, SetMenuDefaultItem, SW_HIDE,
                                                  TrackPopupMenu, HICON, ICONINFO, IDI_ERROR, IDI_INFORMATION, IDI_QUESTION,
                                                  IDI_WARNING, IDYES, MB_ICONINFORMATION, MB_ICONWARNING, MB_OK, MB_SETFOREGROUND,
                                                  MB_YESNO, MF_CHECKED, MF_GRAYED, MF_POPUP, MF_SEPARATOR, MF_STRING, MSG, SM_CXSMICON, SW_SHOWNORMAL, TPM_NONOTIFY,
                                                  TPM_RETURNCMD, TPM_RIGHTBUTTON, WM_APP, WM_CLOSE, WM_CONTEXTMENU, WM_DESTROY,
                                                  WM_ENDSESSION, WM_NULL, WNDCLASSEXW, WS_EX_TOOLWINDOW, WS_OVERLAPPED};

/// The icon's messages to the window (uCallbackMessage).
const CALLBACK: u32 = WM_APP + 1;
/// The poller's: what to show changed.
const CHANGED: u32 = WM_APP + 2;
/// NIN_KEYSELECT: NIN_SELECT | NINF_KEY, Enter or Space on the focused icon.
const NIN_KEYSELECT: u32 = NIN_SELECT | 1;
/// The menu's items.
const OPEN: usize = 1;
const BROWSER: usize = 2;
const TERMINAL: usize = 3;
const UPDATE: usize = 4;
const EXIT: usize = 5;
/// The selected interface: "terminal"; anything else, or nothing, is the browser.
const SETTINGS: &str = r"Software\platmon";
const INTERFACE: &str = "TrayInterface";
/// The installed service's name (package_msi.py, install-service.cmd).
const SERVICE: &str = "platmon";
const RUN: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";

static SHOWN: Mutex<Option<Shown>> = Mutex::new(None);
static ADDR: OnceLock<String> = OnceLock::new();
static URL: OnceLock<String> = OnceLock::new();
/// A check for updates is running, or its answer is still on the screen: one at a time.
static CHECKING: AtomicBool = AtomicBool::new(false);
static WINDOW: AtomicUsize = AtomicUsize::new(0);
static TASKBAR_CREATED: AtomicU32 = AtomicU32::new(0);
/// platmon's icon for each level, in LEVELS' order, made once (a null handle: it could not be made).
static ICONS: OnceLock<[usize; 4]> = OnceLock::new();
const LEVELS: [Level; 4] = [Level::Ok, Level::Warning, Level::Critical, Level::Down];

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

/// Output for --help, --version and errors: the parent's console when there is no standard handle (a GUI
/// program started from cmd or PowerShell); a pipe or file given by the caller stays.
pub fn attach_console() {
    // SAFETY: plain calls; AttachConsole fails harmlessly without a parent console.
    unsafe {
        if GetStdHandle(STD_OUTPUT_HANDLE).is_null() && GetStdHandle(STD_ERROR_HANDLE).is_null() {
            AttachConsole(ATTACH_PARENT_PROCESS);
        }
    }
}

pub fn open(url: &str) {
    shell_execute("open", url, "", SW_SHOWNORMAL);
}

/// Opens a file or an address as Explorer does ("runas": as administrator, after Windows has asked the user); a
/// console program gets a window of its own, the user's default terminal.
fn shell_execute(verb: &str, file: &str, parameters: &str, show: i32) {
    let (verb, file, parameters) = (wide(verb), wide(file), wide(parameters));
    // SAFETY: NUL-terminated strings that outlive the call.
    unsafe { ShellExecuteW(std::ptr::null_mut(), verb.as_ptr(), file.as_ptr(), parameters.as_ptr(), std::ptr::null(), show) };
}

/// cmd.exe's parameters to run command for addr: its window closes with the command (Ctrl+C), but waits for a key
/// after a failure, so that its message (the service is not running, no platmon.exe) can be read.
fn terminal_parameters(command: &std::path::Path, addr: &str) -> String {
    format!("/d /s /c \"\"{}\" {} || pause\"", command.display(), addr)
}

/// The platmon command beside this program, for the same service, in a terminal.
fn open_terminal(addr: &str) {
    let Ok(tray) = std::env::current_exe() else { return };
    let cmd = std::env::var("ComSpec").unwrap_or_else(|_| r"C:\Windows\System32\cmd.exe".into());
    shell_execute("open", &cmd, &terminal_parameters(&tray.with_file_name("platmon.exe"), addr), SW_SHOWNORMAL);
}

/// Whether the user selected the terminal: read at each use, so that several trays agree.
fn terminal_selected() -> bool {
    let (key, name, mut buf) = (wide(SETTINGS), wide(INTERFACE), [0u16; 16]);
    let mut size = std::mem::size_of_val(&buf) as u32;
    // SAFETY: NUL-terminated strings; the buffer's size is given in bytes, and RRF_RT_REG_SZ terminates what it writes.
    let code = unsafe {
        RegGetValueW(HKEY_CURRENT_USER, key.as_ptr(), name.as_ptr(), RRF_RT_REG_SZ, std::ptr::null_mut(), buf.as_mut_ptr().cast(), &mut size)
    };
    code == 0 && buf.starts_with(&wide("terminal"))
}

fn select_interface(terminal: bool) {
    let (key, name, data) = (wide(SETTINGS), wide(INTERFACE), wide(if terminal { "terminal" } else { "browser" }));
    // SAFETY: NUL-terminated strings and the data's length in bytes, terminator included; the key is made if missing.
    unsafe { RegSetKeyValueW(HKEY_CURRENT_USER, key.as_ptr(), name.as_ptr(), REG_SZ, data.as_ptr().cast(), (data.len() * 2) as u32) };
}

/// A click: the selected interface.
fn open_selected() {
    if terminal_selected() {
        if let Some(addr) = ADDR.get() { open_terminal(addr) }
    } else if let Some(url) = URL.get() {
        open(url)
    }
}

/// Whether the service the installer or install-service.cmd made is there and not stopped; any user may ask.
fn service_running(name: &str) -> bool {
    // SAFETY: NUL-terminated strings; each handle is closed once, after its last use.
    unsafe {
        let manager = OpenSCManagerW(std::ptr::null(), std::ptr::null(), SC_MANAGER_CONNECT);
        if manager.is_null() { return false }
        let service = OpenServiceW(manager, wide(name).as_ptr(), SERVICE_QUERY_STATUS);
        let mut status = SERVICE_STATUS::default();
        let known = !service.is_null() && QueryServiceStatus(service, &mut status) != 0;
        if !service.is_null() { CloseServiceHandle(service); }
        CloseServiceHandle(manager);
        known && !matches!(status.dwCurrentState, SERVICE_STOPPED | SERVICE_STOP_PENDING)
    }
}

/// Stops the service with Windows's own sc.exe as administrator. It starts again with Windows.
fn stop_service() {
    let mut buf = [0u16; 260];
    // SAFETY: the buffer's length is given. Not %SystemRoot%: what runs as administrator is not taken from the environment.
    let n = unsafe { GetSystemDirectoryW(buf.as_mut_ptr(), buf.len() as u32) } as usize;
    if n == 0 || n >= buf.len() { return }
    shell_execute("runas", &format!(r"{}\sc.exe", String::from_utf16_lossy(&buf[..n])), &format!("stop {}", SERVICE), SW_HIDE);
}

/// Some(command): HKCU\...\Run\platmon-tray = command; None: that value removed.
pub fn autostart(command: Option<&str>) -> Result<String, String> {
    let (key, name) = (wide(RUN), wide("platmon-tray"));
    // SAFETY: NUL-terminated strings and the data's length in bytes, terminator included.
    let code = unsafe {
        match command {
            Some(c) => {
                let data = wide(c);
                RegSetKeyValueW(HKEY_CURRENT_USER, key.as_ptr(), name.as_ptr(), REG_SZ, data.as_ptr().cast(), (data.len() * 2) as u32)
            }
            None => RegDeleteKeyValueW(HKEY_CURRENT_USER, key.as_ptr(), name.as_ptr()),
        }
    };
    let place = format!(r"HKEY_CURRENT_USER\{}\platmon-tray", RUN);
    match (command, code) {
        (Some(c), 0) => Ok(format!("wrote {} = {}: platmon-tray starts at your next login", place, c)),
        (None, 0) => Ok(format!("removed {}", place)),
        (None, 2) => Ok(format!("{} does not exist; nothing to remove", place)), // ERROR_FILE_NOT_FOUND
        (_, code) => Err(format!("cannot change {} ({})", place, crate::net::reason(&std::io::Error::from_raw_os_error(code as i32)))),
    }
}

/// platmon's icon for level at size × size pixels: a top-down 32-bit color bitmap with its alpha, and an empty
/// mask (the alpha decides); null when GDI refuses.
unsafe fn make_icon(level: Level, size: usize) -> HICON {
    let header = BITMAPINFOHEADER { biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32, biWidth: size as i32, biHeight: -(size as i32),
                                    biPlanes: 1, biBitCount: 32, biCompression: BI_RGB, ..Default::default() };
    let info = BITMAPINFO { bmiHeader: header, ..Default::default() };
    let mut bits = std::ptr::null_mut();
    let color = CreateDIBSection(std::ptr::null_mut(), &info, DIB_RGB_COLORS, &mut bits, std::ptr::null_mut(), 0);
    if color.is_null() || bits.is_null() {
        return std::ptr::null_mut();
    }
    let pixels = crate::icon::pixels(level, size); // 0xAARRGGBB: B, G, R, A in memory, as the DIB has them
    std::ptr::copy_nonoverlapping(pixels.as_ptr(), bits.cast::<u32>(), pixels.len());
    let mask_bits = vec![0u8; size.div_ceil(16) * 2 * size]; // 1 bit a pixel, rows padded to 16 bits
    let mask = CreateBitmap(size as i32, size as i32, 1, 1, mask_bits.as_ptr().cast());
    let info = ICONINFO { fIcon: 1, hbmMask: mask, hbmColor: color, ..Default::default() };
    let icon = if mask.is_null() { std::ptr::null_mut() } else { CreateIconIndirect(&info) }; // copies both bitmaps
    DeleteObject(color);
    if !mask.is_null() {
        DeleteObject(mask);
    }
    icon
}

/// Adds, changes or removes the icon as SHOWN has it.
unsafe fn notify(hwnd: HWND, action: u32) -> bool {
    let Some(shown) = SHOWN.lock().unwrap_or_else(|e| e.into_inner()).clone() else { return false };
    let mut d = NOTIFYICONDATAW { cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32, hWnd: hwnd, uID: 1,
                                  uFlags: NIF_MESSAGE | NIF_ICON | NIF_TIP | NIF_SHOWTIP, uCallbackMessage: CALLBACK, ..Default::default() };
    let made = ICONS.get().map_or(0, |icons| icons[LEVELS.iter().position(|l| *l == shown.level).unwrap()]);
    d.hIcon = if made != 0 {
        made as HICON
    } else {
        let stock = match shown.level {
            Level::Ok => IDI_INFORMATION,
            Level::Warning => IDI_WARNING,
            Level::Critical => IDI_ERROR,
            Level::Down => IDI_QUESTION,
        };
        LoadIconW(std::ptr::null_mut(), stock)
    };
    let tip: Vec<u16> = shown.tip(TIP_UNITS).encode_utf16().collect();
    d.szTip[..tip.len()].copy_from_slice(&tip); // at most 127 units: the terminator stays 0
    let ok = Shell_NotifyIconW(action, &d) != 0;
    if ok && action == NIM_ADD {
        d.Anonymous.uVersion = NOTIFYICON_VERSION_4; // NIN_SELECT and NIN_KEYSELECT, NIF_SHOWTIP's tooltip
        Shell_NotifyIconW(NIM_SETVERSION, &d);
    }
    ok
}

/// The menu at the pointer, until an item is chosen or it is dismissed.
unsafe fn menu(hwnd: HWND) {
    let menu = CreatePopupMenu();
    if menu.is_null() { return }
    let checking = CHECKING.load(Ordering::Relaxed);
    AppendMenuW(menu, MF_STRING, OPEN, wide("Open platmon").as_ptr());
    let interfaces = CreatePopupMenu(); // destroyed with the menu it is in
    if !interfaces.is_null() {
        let terminal = terminal_selected();
        for (id, label, selected) in [(BROWSER, "Browser", !terminal), (TERMINAL, "Terminal", terminal)] {
            AppendMenuW(interfaces, if selected { MF_STRING | MF_CHECKED } else { MF_STRING }, id, wide(label).as_ptr());
        }
        AppendMenuW(menu, MF_POPUP, interfaces as usize, wide("Select interface").as_ptr());
    }
    AppendMenuW(menu, MF_SEPARATOR, 0, std::ptr::null());
    AppendMenuW(menu, if checking { MF_STRING | MF_GRAYED } else { MF_STRING }, UPDATE, wide("Check for updates").as_ptr());
    AppendMenuW(menu, MF_SEPARATOR, 0, std::ptr::null());
    AppendMenuW(menu, MF_STRING, EXIT, wide("Exit").as_ptr());
    SetMenuDefaultItem(menu, OPEN as u32, 0); // what a click does
    let mut at = POINT { x: 0, y: 0 };
    GetCursorPos(&mut at);
    SetForegroundWindow(hwnd); // without it, and the WM_NULL after, the menu stays when the user clicks elsewhere
    let chosen = TrackPopupMenu(menu, TPM_RETURNCMD | TPM_NONOTIFY | TPM_RIGHTBUTTON, at.x, at.y, 0, hwnd, std::ptr::null());
    PostMessageW(hwnd, WM_NULL, 0, 0);
    DestroyMenu(menu);
    match chosen as usize {
        OPEN => open_selected(),
        BROWSER | TERMINAL => select_interface(chosen as usize == TERMINAL),
        UPDATE => check_for_updates(),
        EXIT => {
            if ADDR.get().is_some_and(|a| crate::local(a)) && service_running(SERVICE) { // another device's goes on
                stop_service(); // returns once the user has answered Windows's question; after a No only the tray ends
            }
            DestroyWindow(hwnd); // WM_DESTROY removes the icon and ends the program
        }
        _ => {}
    }
}

/// Asks GitHub and says the answer, on a thread of its own: the icon goes on following the service.
fn check_for_updates() {
    if CHECKING.swap(true, Ordering::Relaxed) { return }
    std::thread::spawn(|| {
        let answer = crate::update::check(crate::version());
        let style = if answer.newer { MB_YESNO | MB_ICONINFORMATION }
                    else if answer.failed { MB_OK | MB_ICONWARNING }
                    else { MB_OK | MB_ICONINFORMATION };
        // SAFETY: NUL-terminated strings that outlive the call; no owner window.
        let pressed = unsafe {
            MessageBoxW(std::ptr::null_mut(), wide(&answer.text).as_ptr(), wide("platmon").as_ptr(), style | MB_SETFOREGROUND)
        };
        if answer.newer && pressed == IDYES {
            open(crate::update::RELEASES);
        }
        CHECKING.store(false, Ordering::Relaxed);
    });
}

unsafe extern "system" fn window(hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    match msg {
        CALLBACK => {
            let event = (l as u32) & 0xffff;
            if event == NIN_SELECT || event == NIN_KEYSELECT {
                open_selected();
            } else if event == WM_CONTEXTMENU { // a right click, Shift+F10 or the menu key
                menu(hwnd);
            }
            0
        }
        CHANGED => {
            if !notify(hwnd, NIM_MODIFY) { // no icon to change (Explorer was not there yet): add it
                notify(hwnd, NIM_ADD);
            }
            0
        }
        WM_ENDSESSION if w != 0 => { // logging off, or Restart Manager closing it for an upgrade (it has a window)
            notify(hwnd, NIM_DELETE);
            std::process::exit(0)
        }
        WM_DESTROY => {
            notify(hwnd, NIM_DELETE);
            PostQuitMessage(0);
            0
        }
        m if m != 0 && m == TASKBAR_CREATED.load(Ordering::Relaxed) => {
            notify(hwnd, NIM_ADD);
            0
        }
        _ => DefWindowProcW(hwnd, msg, w, l),
    }
}

fn fail(text: &str) -> ! {
    attach_console();
    eprintln!("platmon-tray: {}", text);
    std::process::exit(1)
}

/// Closes the tray that shows addr already in this session; false when it stays (it is elevated and this one is
/// not, or it hangs). Its window's title is `title`; 1.13.0 and earlier had the class name there whatever the host,
/// taken for the default host's, which is what the installer starts at login.
unsafe fn replace(class: &[u16], title: &[u16], addr: &str) -> bool {
    let mut titles = vec![title];
    if addr == format!("localhost:{}", crate::PORT) {
        titles.push(class);
    }
    for t in titles {
        let old = FindWindowW(class.as_ptr(), t.as_ptr());
        if old.is_null() { continue }
        PostMessageW(old, WM_CLOSE, 0, 0); // destroys its window, which removes its icon and ends it
        for _ in 0..40 {
            if IsWindow(old) == 0 { break }
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        if IsWindow(old) != 0 { return false }
    }
    true
}

pub fn run(addr: &str) -> ! {
    let _ = ADDR.set(addr.to_string());
    let _ = URL.set(crate::url(addr));
    *SHOWN.lock().unwrap_or_else(|e| e.into_inner()) = Some(crate::waiting(addr));
    let class = wide("platmon-tray");
    let title = wide(&format!("platmon-tray {}", addr));
    // SAFETY: the window class and window are created once with NUL-terminated names that live to the end of
    // this function, which never returns; the message loop is this thread's.
    unsafe {
        let instance = GetModuleHandleW(std::ptr::null());
        let wc = WNDCLASSEXW { cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32, lpfnWndProc: Some(window), hInstance: instance,
                               lpszClassName: class.as_ptr(), ..Default::default() };
        if RegisterClassExW(&wc) == 0 {
            fail("cannot register the window class");
        }
        TASKBAR_CREATED.store(RegisterWindowMessageW(wide("TaskbarCreated").as_ptr()), Ordering::Relaxed);
        // two started at once (both Run values at login) take turns, so that the second finds the first's window
        let turn = CreateMutexW(std::ptr::null(), 0, title.as_ptr());
        WaitForSingleObject(turn, 5000);
        if !replace(&class, &title, addr) {
            std::process::exit(0); // its icon is there
        }
        let hwnd = CreateWindowExW(WS_EX_TOOLWINDOW, class.as_ptr(), title.as_ptr(), WS_OVERLAPPED, 0, 0, 0, 0, std::ptr::null_mut(),
                                   std::ptr::null_mut(), instance, std::ptr::null());
        if hwnd.is_null() {
            fail("cannot create the window");
        }
        ReleaseMutex(turn);
        WINDOW.store(hwnd as usize, Ordering::Relaxed);
        // Restart Manager starts it again, with its host, after an upgrade that closed it (msiexec /qn)
        RegisterApplicationRestart(wide(addr).as_ptr(), RESTART_NO_CRASH | RESTART_NO_HANG | RESTART_NO_REBOOT);
        let size = GetSystemMetrics(SM_CXSMICON).max(16) as usize; // the notification area's icon size
        let _ = ICONS.set(LEVELS.map(|l| make_icon(l, size) as usize)); // kept for the process's life
        notify(hwnd, NIM_ADD); // may fail before Explorer runs; TaskbarCreated adds it then
        let addr = addr.to_string();
        std::thread::spawn(move || crate::watch(&addr, |shown| {
            *SHOWN.lock().unwrap_or_else(|e| e.into_inner()) = Some(shown);
            PostMessageW(WINDOW.load(Ordering::Relaxed) as HWND, CHANGED, 0, 0);
        }));
        let mut msg: MSG = std::mem::zeroed();
        while GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) > 0 {
            DispatchMessageW(&msg);
        }
    }
    std::process::exit(0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::windows::process::CommandExt;

    #[test]
    fn a_service_runs_or_does_not() {
        assert!(service_running("RpcSs")); // always there
        assert!(!service_running("platmon-no-such-service"));
    }

    /// cmd.exe itself runs the line: a folder with a blank and an ampersand, and the pause only after a failure.
    #[test]
    fn the_terminal_waits_only_after_a_failure() {
        let folder = std::env::temp_dir().join(format!("platmon tray & test {}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let command = folder.join("platmon.exe");
        std::fs::copy(std::env::current_exe().unwrap(), &command).unwrap(); // this test program: any with both outcomes
        let run = |command: &std::path::Path, argument: &str| {
            let parameters = terminal_parameters(command, argument).replace("|| pause", "|| echo paused");
            let out = std::process::Command::new("cmd.exe").raw_arg(parameters).output().unwrap();
            String::from_utf8_lossy(&out.stdout).into_owned()
        };
        let (good, bad, missing) = (run(&command, "--help"), run(&command, "--no-such-option"), run(&folder.join("none.exe"), "h:1"));
        std::fs::remove_dir_all(&folder).unwrap();
        assert!(good.contains("Usage") && !good.contains("paused"), "{}", good);
        assert!(bad.contains("paused"), "{}", bad);
        assert!(missing.contains("paused"), "{}", missing);
    }
}
