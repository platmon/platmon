# does an IPv4 port-0 bind or connect land on a port only a v6-only [::] listener (SO_REUSEADDR) holds, and does [::] port 0 avoid IPv4-held ports?
import socket
def v6():
    s = socket.socket(socket.AF_INET6); s.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)
    s.setsockopt(socket.IPPROTO_IPV6, socket.IPV6_V6ONLY, 1); s.bind(("::", 0)); s.listen(1); return s
keep = [v6() for _ in range(10000)]; ports = {s.getsockname()[1] for s in keep}
srv = socket.socket(); srv.bind(("127.0.0.1", 0)); srv.listen(4096)
b = c = 0
for _ in range(3000):
    s = socket.socket(); s.bind(("127.0.0.1", 0)); b += s.getsockname()[1] in ports; s.close()
    k = socket.socket(); k.connect(srv.getsockname()); c += k.getsockname()[1] in ports; srv.accept()[0].close(); k.close()
print(f"IPv4 port 0 on a [::]-held port: bind {b}/3000, connect {c}/3000 (10000 of ~28000 held)")
for s in keep: s.close()
keep = []
for _ in range(10000):
    s = socket.socket(); s.bind(("127.0.0.1", 0)); s.listen(1); keep.append(s)
ports = {s.getsockname()[1] for s in keep}
h = 0
for _ in range(3000):
    s = v6(); h += s.getsockname()[1] in ports; s.close()
print(f"[::] port 0 on an IPv4-held port: {h}/3000 (10000 of ~28000 held)")
