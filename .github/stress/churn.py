# IPv4 port churn as parallel tests make it: loopback listeners on port 0 and connects to them, each held briefly
import socket, sys, time
srv = socket.socket(); srv.bind(("127.0.0.1", 0)); srv.listen(4096); srv.setblocking(False)
held = []
while True:
    s = socket.socket(); s.bind(("127.0.0.1", 0)); s.listen(1); held.append(s)
    c = socket.socket(); c.setblocking(False); c.connect_ex(srv.getsockname()); held.append(c)
    try:
        while True: srv.accept()[0].close()
    except BlockingIOError: pass
    if len(held) > int(sys.argv[1]):
        for x in held[:200]: x.close()
        del held[:200]
