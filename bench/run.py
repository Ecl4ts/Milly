"""Compares the memory use of this library with discord.py on identical synthetic events.

    python bench/run.py [--guilds 1000] [--members 100] [--messages 5000] [--settle 10] [--python PATH] [--json FILE]

    python bench/run.py --soak 60 [--guilds 100]

--soak runs only this library for that many minutes, with reconnects and members coming and going all the time, and
fails if memory still grows in the second half. --python is an interpreter with discord.py 2.7.1 installed; by default a virtual environment is made in bench/out.
See bench/README.md for what is measured.
"""
import argparse
import ctypes
import json
import os
import platform
import subprocess
import sys
import time
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
OUT = ROOT / 'bench' / 'out'


def memory(pid: int) -> dict[str, float]:
    """The peak and current memory of a process in MB: resident, and private where the system tells."""
    if os.name == 'nt':
        class Counters(ctypes.Structure):
            _fields_ = [('cb', ctypes.c_uint32), ('faults', ctypes.c_uint32)] + [
                (name, ctypes.c_size_t)
                for name in ('peak_rss', 'rss', 'qpp', 'qp', 'qpnp', 'qnp', 'pagefile', 'peak_pagefile', 'private')
            ]

        kernel32, psapi = ctypes.WinDLL('kernel32'), ctypes.WinDLL('psapi')
        kernel32.OpenProcess.restype = ctypes.c_void_p
        handle = ctypes.c_void_p(kernel32.OpenProcess(0x0410, False, pid))
        counters = Counters(cb=ctypes.sizeof(Counters))
        psapi.GetProcessMemoryInfo(handle, ctypes.byref(counters), counters.cb)
        kernel32.CloseHandle(handle)
        # Commit charge, unlike the working set, does not shrink when Windows trims an idle process.
        return {'peak': counters.peak_pagefile / 2**20, 'now': counters.private / 2**20}
    if sys.platform == 'linux':
        lines = Path(f'/proc/{pid}/status').read_text().splitlines()
        status = dict(line.split(':', 1) for line in lines if ':' in line)
        return {'peak': int(status['VmHWM'].split()[0]) / 1024, 'now': int(status['VmRSS'].split()[0]) / 1024}
    rss = subprocess.run(['ps', '-o', 'rss=', '-p', str(pid)], capture_output=True, text=True).stdout
    return {'peak': int(rss) / 1024, 'now': int(rss) / 1024}


def real_pid(process: subprocess.Popen) -> int:
    """A virtual environment's python.exe on Windows only starts the real interpreter as a child."""
    if os.name != 'nt':
        return process.pid
    query = f'(Get-CimInstance Win32_Process -Filter "ParentProcessId={process.pid}").ProcessId'
    out = subprocess.run(['powershell', '-NoProfile', '-Command', query], capture_output=True, text=True).stdout
    children = [int(line) for line in out.split() if line.isdigit()]
    return max(children, key=lambda pid: memory(pid)['now'], default=process.pid)


def build() -> tuple[Path, Path]:
    command = ['cargo', 'build', '--release', '--workspace', '--bin', 'bench_server', '--example', 'bench_client',
               '--message-format', 'json']
    out = subprocess.run(command, cwd=ROOT, check=True, stdout=subprocess.PIPE, text=True).stdout
    paths = [m['executable'] for m in map(json.loads, out.splitlines()) if m.get('executable')]
    return tuple(next(Path(p) for p in paths if Path(p).stem == name) for name in ('bench_server', 'bench_client'))


def python_with_discord(given: str | None) -> str:
    if given:
        return given
    venv = OUT / 'venv'
    python = venv / ('Scripts/python.exe' if os.name == 'nt' else 'bin/python')
    if not python.exists():
        subprocess.run([sys.executable, '-m', 'venv', str(venv)], check=True)
        subprocess.run([str(python), '-m', 'pip', '-q', 'install', 'discord.py==2.7.1'], check=True)
    return str(python)


def measure(name: str, command: list[str], server: Path, sizes: list[int], settle: float) -> dict:
    feeder = subprocess.Popen([server, *map(str, sizes)], stdout=subprocess.PIPE, text=True)
    api, gateway = (feeder.stdout.readline().split()[1] for _ in range(2))
    started = time.perf_counter()
    client = subprocess.Popen([*command, api, gateway], stdout=subprocess.PIPE, text=True)
    try:
        assert feeder.stdout.readline().strip() == 'sent', 'the client disconnected early'
        ready = client.stdout.readline().strip()
        assert ready.startswith('ready'), f'{name} did not become ready'
        took = time.perf_counter() - started
        time.sleep(settle)
        result = memory(real_pid(client))
        print(f'{name:12} peak {result["peak"]:7.1f} MB   settled {result["now"]:7.1f} MB   {ready[6:]}   {took:.1f} s')
        return result | {'ready': ready[6:], 'seconds': round(took, 1)}
    finally:
        for process in (client, feeder):
            if process.poll() is None:
                if os.name == 'nt':
                    subprocess.run(['taskkill', '/F', '/T', '/PID', str(process.pid)], capture_output=True)
                process.kill()
            process.wait()


def soak(server: Path, client: Path, guilds: int, members: int, minutes: int) -> str | None:
    """Runs the soak test and returns what went wrong."""
    feeder = subprocess.Popen([server, str(guilds), str(members), '0', str(minutes)], stdout=subprocess.PIPE, text=True)
    api, gateway = (feeder.stdout.readline().split()[1] for _ in range(2))
    bot = subprocess.Popen([client, api, gateway, 'soak'])
    samples, started = [], time.monotonic()
    try:
        # The server writes a line for each connection, so a sample is taken about every 40 seconds.
        for line in feeder.stdout:
            samples.append(memory(bot.pid)['now'])
            print(f'{(time.monotonic() - started) / 60:5.1f} min {samples[-1]:7.1f} MB   {line.strip()}', flush=True)
            if line.strip() == 'done':
                break
        else:
            return 'the server stopped'
        if bot.poll() is not None:
            return 'the bot stopped'
    finally:
        bot.kill()
        feeder.kill()
    quarter = max(len(samples) // 4, 1)
    third, last = (sorted(part)[len(part) // 2] for part in (samples[-2 * quarter:-quarter], samples[-quarter:]))
    print(f'median of the third quarter {third:.1f} MB, of the last quarter {last:.1f} MB ({last / third - 1:+.1%})')
    return 'memory still grows' if last > third * 1.05 else None


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument('--guilds', type=int, default=1000)
    parser.add_argument('--members', type=int, default=100, help='per guild')
    parser.add_argument('--messages', type=int, default=5000)
    parser.add_argument('--settle', type=float, default=10)
    parser.add_argument('--soak', type=int, metavar='MINUTES')
    parser.add_argument('--python')
    parser.add_argument('--json')
    args = parser.parse_args()
    OUT.mkdir(parents=True, exist_ok=True)
    if args.soak:
        raise SystemExit(soak(*build(), args.guilds, args.members, args.soak))
    python = python_with_discord(args.python)
    server, client = build()
    sizes = [args.guilds, args.members, args.messages]
    print(f'{args.guilds} guilds, {args.guilds * args.members} members, {args.messages} messages; {platform.platform()}')
    rust = measure('Rust', [client], server, sizes, args.settle)
    py = measure('discord.py', [python, str(ROOT / 'bench' / 'client.py')], server, sizes, args.settle)
    ratio = {key: rust[key] / py[key] for key in ('peak', 'now')}
    print(f'Rust uses {ratio["peak"]:.0%} of the peak and {ratio["now"]:.0%} of the settled memory (target: 33%)')
    if args.json:
        Path(args.json).write_text(json.dumps({'sizes': sizes, 'rust': rust, 'discord.py': py, 'ratio': ratio}, indent=1))


if __name__ == '__main__':
    main()
