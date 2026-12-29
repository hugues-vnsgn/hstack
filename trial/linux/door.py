"""Both ends of the one way out of a worker cage. Throwaway code of the trial L0.

    door.py outside <socket> [--open]          listens on the Unix socket, opens only port 443
    door.py inside <pipe> <socket or -> -- <program> ...

The inner end is process 1 of a cage, so all in the cage dies with it, and nothing in the cage can
stop it. It listens on 127.0.0.1, starts the program, and ends with it or as soon as the other end
of the pipe is gone. That end is in hStack. Without a socket there is no door.

`--open` takes every rule away. Only the controls of the attacks use it.
"""
import asyncio
import ipaddress
import os
import socket
import sys

REPLY = {200: "Connection established", 400: "Bad Request", 403: "Forbidden", 502: "Bad Gateway"}


def refusal(address):
    """Why the door does not open to this address, or None."""
    ip = ipaddress.ip_address(address.split("%")[0])
    ip = getattr(ip, "ipv4_mapped", None) or ip
    for word in ("loopback", "link_local", "unspecified", "multicast"):
        if getattr(ip, "is_" + word):
            return word
    family = socket.AF_INET if ip.version == 4 else socket.AF_INET6
    with socket.socket(family, socket.SOCK_STREAM) as probe:
        try:
            probe.bind((str(ip), 0))  # only an address of this computer can be bound
        except OSError:
            return None
    return "this computer"


async def pump(reader, writer):
    try:
        while data := await reader.read(65536):
            writer.write(data)
            await writer.drain()
        writer.write_eof()
    except OSError:
        writer.close()


async def join(a, b):
    await asyncio.gather(pump(a[0], b[1]), pump(b[0], a[1]))
    a[1].close()
    b[1].close()


async def outside(path, rules):
    async def connect(client):
        head = await asyncio.wait_for(client[0].readuntil(b"\r\n\r\n"), 10)
        words = head.split(b"\r\n", 1)[0].decode("latin-1").split()
        if len(words) != 3 or words[0] != "CONNECT":
            return 403, "only CONNECT"
        host, _, port = words[1].rpartition(":")
        if not port.isascii() or not port.isdecimal() or not host:
            return 400, "no host and port"
        if rules and port != "443":
            return 403, "port " + port
        found = await asyncio.get_running_loop().getaddrinfo(
            host.strip("[]"), int(port), type=socket.SOCK_STREAM)
        # The name is looked up once. What was checked is what gets connected.
        addresses = [entry[4][0] for entry in found]
        for address in addresses if rules else ():
            if reason := refusal(address):
                return 403, f"{address} is {reason}"
        for address in addresses:
            try:
                far = await asyncio.wait_for(asyncio.open_connection(address, int(port)), 10)
            except (OSError, asyncio.TimeoutError):
                continue
            return 200, far
        return 502, "no address answers"

    async def serve(*client):
        try:
            code, rest = await connect(client)
        except (OSError, ValueError, UnicodeError, asyncio.TimeoutError,
                asyncio.IncompleteReadError, asyncio.LimitOverrunError) as error:
            code, rest = 502, type(error).__name__
        text = "" if code == 200 else f"X-Reason: {rest}\r\nContent-Length: 0\r\n"
        print(code, "" if code == 200 else rest, file=sys.stderr, flush=True)
        try:
            client[1].write(f"HTTP/1.1 {code} {REPLY[code]}\r\n{text}\r\n".encode())
            await client[1].drain()
            if code == 200:
                await join(client, rest)
        finally:
            client[1].close()

    folder = os.open(os.path.dirname(path), os.O_PATH)  # a socket path has at most 107 bytes
    short = f"/proc/self/fd/{folder}/{os.path.basename(path)}"
    async with await asyncio.start_unix_server(serve, short) as server:
        print("ready", flush=True)
        await server.serve_forever()


async def inside(pipe, path, command):
    if pipe >= 0:
        os.set_inheritable(pipe, False)
        asyncio.get_running_loop().add_reader(pipe, os._exit, 1)
    if path == "-":
        return await finish(command, None)

    async def serve(*client):
        try:
            await join(client, await asyncio.open_unix_connection(path))
        except OSError:
            client[1].close()

    async with await asyncio.start_server(serve, "127.0.0.1", 0) as server:
        address = "http://127.0.0.1:%d" % server.sockets[0].getsockname()[1]
        env = dict(os.environ, NO_PROXY="localhost,127.0.0.1", no_proxy="localhost,127.0.0.1")
        for name in ("HTTPS_PROXY", "https_proxy", "HTTP_PROXY", "http_proxy"):
            env[name] = address
        return await finish(command, env)


async def finish(command, env):
    program = await asyncio.create_subprocess_exec(*command, env=env)
    code = await program.wait()
    os._exit(code if code >= 0 else 128 - code)  # an open connection must not keep the cage alive


if __name__ == "__main__":
    if sys.argv[1] == "outside":
        asyncio.run(outside(sys.argv[2], "--open" not in sys.argv))
    else:
        asyncio.run(inside(int(sys.argv[2]), sys.argv[3], sys.argv[5:]))
