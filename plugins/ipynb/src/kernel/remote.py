"""在远程主机上启动内核，并通过标准输入和输出转发它的各个通道。"""

import json
import os
import shutil
import signal
import socket
import struct
import subprocess
import sys
import tempfile
import threading
import time
import traceback

OPEN, DATA, CLOSE, INTERRUPT, PING = range(1, 6)
HEAD = struct.Struct(">BII")
# 这段时间内没有收到任何内容时，视为连接已断开。
SILENCE = 1800

source, sink = sys.stdin.buffer, sys.stdout.buffer
config = json.loads(source.readline())
# 套接字的路径不能超过约 100 字节。
folder = tempfile.mkdtemp(prefix="winc-ipynb-", dir="/tmp" if len(tempfile.gettempdir()) > 70 else None)
base = os.path.join(folder, "k")
sending = threading.Lock()
connections = {}
kernel = None
heard = time.monotonic()
stopping = threading.Lock()


def send(kind, number, data=b""):
    with sending:
        try:
            sink.write(HEAD.pack(kind, number, len(data)) + data)
            sink.flush()
        except (OSError, ValueError):
            pass


class Connection:
    """一条到内核的连接。连上之前收到的内容先保存。"""

    def __init__(self, number, port):
        self.number = number
        self.port = port
        self.lock = threading.Lock()
        self.waiting = b""
        self.socket = None
        self.closed = False
        self.thread = threading.Thread(target=self.run, daemon=True)
        self.thread.start()

    def run(self):
        while not self.closed and kernel.poll() is None:
            peer = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
            try:
                peer.connect("%s-%d" % (base, self.port))
                with self.lock:
                    peer.sendall(self.waiting)
                    self.socket = peer
                while True:
                    data = peer.recv(65536)
                    if not data:
                        break
                    send(DATA, self.number, data)
                break
            except OSError:
                peer.close()
                if self.socket is not None:
                    break
                time.sleep(0.05)
        send(CLOSE, self.number)

    def write(self, data):
        with self.lock:
            if self.socket is None:
                self.waiting += data
                return
            try:
                self.socket.sendall(data)
            except OSError:
                pass

    def close(self):
        self.closed = True
        with self.lock:
            if self.socket is not None:
                try:
                    self.socket.shutdown(socket.SHUT_RDWR)
                except OSError:
                    pass


def start():
    ports = dict(zip(("shell_port", "iopub_port", "stdin_port", "control_port", "hb_port"), range(1, 6)))
    path = os.path.join(folder, "kernel.json")
    with os.fdopen(os.open(path, os.O_WRONLY | os.O_CREAT | os.O_EXCL, 0o600), "w") as file:
        json.dump(dict(ports, ip=base, transport="ipc", key=config["key"],
                       signature_scheme="hmac-sha256", kernel_name=config["name"]), file)
    argv = [arg.replace("{connection_file}", path).replace("{resource_dir}", config["dir"])
            for arg in config["argv"]]
    if argv[0] in ("python", "python3") and shutil.which(argv[0]) is None:
        argv[0] = "python3" if argv[0] == "python" else "python"
    env = dict(os.environ, JPY_PARENT_PID=str(os.getpid()))
    env.update(config["env"])
    return subprocess.Popen(argv, cwd=config["cwd"], env=env, stdin=subprocess.DEVNULL,
                            stdout=subprocess.DEVNULL, start_new_session=True)


def signal_group(number):
    try:
        os.killpg(kernel.pid, number)
    except OSError:
        pass


def stop():
    """结束内核和它启动的进程，删除临时文件，然后退出。"""
    stopping.acquire()
    if kernel is not None:
        if kernel.poll() is None:
            signal_group(signal.SIGTERM)
            try:
                kernel.wait(2)
            except subprocess.TimeoutExpired:
                pass
        signal_group(signal.SIGKILL)
        kernel.wait()
        for connection in list(connections.values()):
            connection.thread.join(1)
    shutil.rmtree(folder, ignore_errors=True)
    os._exit(0)


def watch():
    while kernel.poll() is None and time.monotonic() - heard < SILENCE:
        time.sleep(0.2)
    stop()


for number in (signal.SIGHUP, signal.SIGINT, signal.SIGTERM):
    signal.signal(number, lambda *_: sys.exit(1))
try:
    kernel = start()
    threading.Thread(target=watch, daemon=True).start()
    sink.write(b"\n@@WINC@@\n")
    sink.flush()
    while True:
        head = source.read(HEAD.size)
        if len(head) < HEAD.size:
            break
        kind, number, size = HEAD.unpack(head)
        data = source.read(size)
        heard = time.monotonic()
        if kind == OPEN:
            connections[number] = Connection(number, data[0])
        elif kind == DATA and number in connections:
            connections[number].write(data)
        elif kind == CLOSE and number in connections:
            connections.pop(number).close()
        elif kind == INTERRUPT:
            signal_group(signal.SIGINT)
except Exception:
    traceback.print_exc()
finally:
    stop()
