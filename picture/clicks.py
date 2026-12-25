"""clicks.py <jjnet.exe> [--mouse]: every click on the picture and on its icon, tried on the whole program.

attacks.py calls single paths of a check build; nobody clicks there, and the windows that only a click opens are not opened. Here the program runs as a
user starts it, and after each click it must still run and show what the click opens. No node is asked, and nothing that is opened is pressed, except
"Windows açılınca başla" in a check build (its entry is another one, Software\\JJDeneme). What is behind the windows, with a node: tests/picture_trials.py.
Without --mouse: on a desktop of its own, which nobody sees, by the messages that Windows sends for a click. With --mouse: the mouse itself moves and
clicks on the screen, and every window that covers the picture is minimized: never on a computer that somebody uses, only on the runners.
Only then is it certain which window a left click opens: the program asks Windows where the mouse is.
The program for users keeps its settings in the user's folder, so it is taken only on a computer that GitHub lends for one job; a check build has a folder of its own.
Exit code 0: all of it opened and the program still ran.
"""
import ctypes
import ctypes.wintypes as w
import os
import pathlib
import re
import shutil
import socket
import subprocess
import sys
import tempfile
import time

IDLE = 0x40
RIGHT, LEFT, LEFT_DOWN, ICON, CANCEL, COMMAND, KEY_DOWN, ENTER = 0x205, 0x202, 0x201, 0x8007, 0x1F, 0x111, 0x100, 0x0D
user, kernel = ctypes.WinDLL('user32', use_last_error=True), ctypes.WinDLL('kernel32', use_last_error=True)
user.CreateDesktopW.restype = w.HANDLE
user.CreateDesktopW.argtypes = [w.LPCWSTR, w.LPCWSTR, ctypes.c_void_p, w.DWORD, w.DWORD, ctypes.c_void_p]
user.FindWindowW.argtypes, user.FindWindowW.restype = [w.LPCWSTR, w.LPCWSTR], w.HWND
user.GetDlgItem.argtypes, user.GetDlgItem.restype = [w.HWND, ctypes.c_int], w.HWND
user.SetThreadDesktop.argtypes = [w.HANDLE]
user.PostMessageW.argtypes = user.SendMessageW.argtypes = [w.HWND, w.UINT, w.WPARAM, w.LPARAM]
user.WindowFromPoint.argtypes, user.WindowFromPoint.restype = [w.POINT], w.HWND
user.GetAncestor.argtypes, user.GetAncestor.restype = [w.HWND, w.UINT], w.HWND
user.GetClassNameW.argtypes = user.GetWindowTextW.argtypes = [w.HWND, w.LPWSTR, ctypes.c_int]
user.ShowWindowAsync.argtypes, user.IsIconic.argtypes = [w.HWND, ctypes.c_int], [w.HWND]
FOUND = ctypes.WINFUNCTYPE(w.BOOL, w.HWND, w.LPARAM)
user.EnumDesktopWindows.argtypes = [w.HANDLE, FOUND, w.LPARAM]
kernel.SetErrorMode(3)
user.SetProcessDPIAware()

mouse = '--mouse' in sys.argv
exe = pathlib.Path([a for a in sys.argv[1:] if not a.startswith('--')][0]).resolve()
check_build = '--ag-klasor\0'.encode('utf-16-le') in exe.read_bytes()
if (mouse or not check_build) and (os.environ.get('GITHUB_ACTIONS'), os.environ.get('RUNNER_ENVIRONMENT')) != ('true', 'github-hosted'):
    sys.exit('the mouse, and the program for users, only on a computer that GitHub lends for one job')
work = pathlib.Path(tempfile.mkdtemp(prefix='jj-clicks-'))
os.environ['LOCALAPPDATA'] = str(work / 'state')
with socket.socket() as s:  # a port at which nobody answers
    s.bind(('127.0.0.1', 0))
    port = s.getsockname()[1]
name = 'jj-clicks'
desk = None if mouse else user.CreateDesktopW(name, None, None, 0, 0x10000000, None)
assert mouse or (desk and user.SetThreadDesktop(desk)), ctypes.get_last_error()
main = 'JJYasayanResimDeneme' if check_build else 'JJYasayanResim'
bad = 0


def windows(pid):
    """{class: window} of the program, those that are shown"""
    out = {}

    def one(h, _):
        who, text = w.DWORD(), ctypes.create_unicode_buffer(80)
        user.GetWindowThreadProcessId(h, ctypes.byref(who))
        user.GetClassNameW(h, text, 80)
        if who.value == pid and user.IsWindowVisible(h):
            out.setdefault(text.value, h)
        return True

    user.EnumDesktopWindows(desk, FOUND(one), 0)
    return out


def said(good, what, more=''):
    """one line for a trial; a red one also stands beside the run on GitHub"""
    global bad
    bad += not good
    print('ok ' if good else 'BAD', what, '' if good else more, flush=True)
    if not good and os.environ.get('CI') == 'true':
        print(f'::error::{what}: {more}'.replace('\n', '%0A'), flush=True)
    return good


def start():
    return run([str(exe), 'picture', '--ag', str(port), *(['--ag-klasor', str(work), '--gunluk', str(work / 'log.txt')] if check_build else [])])


class STARTUPINFO(ctypes.Structure):
    _fields_ = [('cb', w.DWORD), ('r', w.LPWSTR), ('desktop', w.LPWSTR), ('title', w.LPWSTR), *[(f'n{i}', w.DWORD) for i in range(8)], ('show', w.WORD), ('r2', w.WORD), ('r3', ctypes.c_void_p),
                ('i', w.HANDLE), ('o', w.HANDLE), ('e', w.HANDLE)]


class PROCESS(ctypes.Structure):
    _fields_ = [('process', w.HANDLE), ('thread', w.HANDLE), ('pid', w.DWORD), ('tid', w.DWORD)]

    def ended(self, ms=0):
        if kernel.WaitForSingleObject(w.HANDLE(self.process), ms):
            return None
        code = w.DWORD()
        kernel.GetExitCodeProcess(w.HANDLE(self.process), ctypes.byref(code))
        return code.value

    def stop(self):
        kernel.TerminateProcess(w.HANDLE(self.process), 1)
        kernel.WaitForSingleObject(w.HANDLE(self.process), 5000)


def run(line):
    s, p = STARTUPINFO(), PROCESS()
    s.cb, s.desktop = ctypes.sizeof(s), None if mouse else name
    if not kernel.CreateProcessW(None, ctypes.create_unicode_buffer(line if isinstance(line, str) else subprocess.list2cmdline(line)), None, None, False, IDLE, None, str(work), ctypes.byref(s), ctypes.byref(p)):
        raise ctypes.WinError(ctypes.get_last_error())
    return p


def until(p, good, seconds=20):
    end = time.time() + seconds
    while time.time() < end and p.ended() is None:
        if (x := good()):
            return x
        time.sleep(0.1)
    return None


def place(h, middle):
    """a point of the picture that belongs to it: (x, y) on the screen. middle: the JJ, otherwise one of the lines"""
    r = w.RECT()
    user.GetWindowRect(h, ctypes.byref(r))
    cx, cy, size = (r.left + r.right) // 2, (r.top + r.bottom) // 2, min(r.right - r.left, r.bottom - r.top)
    if not mouse:
        return (cx, cy) if middle else (cx + size // 4, cy + size // 4)
    # the program is only where a pixel of it lies, and the pixels move: look again for a while. The JJ is in the middle of the screen; the program counts up to 70 units
    # from there as the JJ (window.h, WM_LBUTTONUP), and a unit is the height of the screen divided by GH
    width, height = user.GetSystemMetrics(0), user.GetSystemMetrics(1)
    cx, cy, jj = width // 2, height // 2, int(70 * height / units())
    end, others = time.time() + 20, set()
    while time.time() < end:
        for k in range(0, jj - 3) if middle else range(jj + 8, height // 2):
            for dx, dy in ((k, 0), (0, k), (-k, 0), (0, -k)):
                at = user.WindowFromPoint(w.POINT(cx + dx, cy + dy))
                if at == h:
                    return cx + dx, cy + dy
                others.add(user.GetAncestor(at, 2))
        for x in others:  # whatever the computer has open lies above the picture, which is always at the bottom
            text, title = ctypes.create_unicode_buffer(80), ctypes.create_unicode_buffer(80)
            user.GetClassNameW(x, text, 80)
            user.GetWindowTextW(x, title, 80)
            if x and text.value not in ('Progman', 'WorkerW', 'Shell_TrayWnd') and user.IsWindowVisible(x) and not user.IsIconic(x):
                print(f'    out of the way: {text.value} "{title.value}"', flush=True)
                user.ShowWindowAsync(x, 6)
        others.clear()
        time.sleep(0.3)
    raise SystemExit(f'BAD the mouse finds no point of the picture; the picture is at {r.left},{r.top},{r.right},{r.bottom}, the screen {width}x{height}')


def units():
    text = ''.join(f.read_text(encoding='utf-8') for f in pathlib.Path(__file__).parent.glob('*.h'))
    return int(re.search(r'\bGH = (\d+)', text)[1])


def click(h, right, middle=False):
    x, y = place(h, middle)
    if mouse:
        for _ in range(20):
            user.SetCursorPos(x, y)
            time.sleep(0.3)
            if user.WindowFromPoint(w.POINT(x, y)) == h:
                break
            x, y = place(h, middle)  # the pixel has moved on meanwhile: the click would go to whatever lies below
        for flag in ((0x8, 0x10) if right else (0x2, 0x4)):
            user.mouse_event(flag, 0, 0, 0, None)
            time.sleep(0.1)
        return
    r = w.RECT()
    user.GetWindowRect(h, ctypes.byref(r))
    at = ((y - r.top) & 0xffff) << 16 | ((x - r.left) & 0xffff)
    user.PostMessageW(h, RIGHT if right else LEFT_DOWN, 0, at)
    if not right:
        user.PostMessageW(h, LEFT, 0, at)


def trial(what, act, opens):
    """a program of its own for each click: act(window), then a window of one of the classes `opens` must be there and the program must run on"""
    p = start()
    try:
        h = until(p, lambda: windows(p.pid).get(main))
        if h:
            time.sleep(1.5)
            act(h)
        got = h and until(p, lambda: next((c for c in opens if c in windows(p.pid)), None))
        if got:
            if got == '#32768':
                user.PostMessageW(h, CANCEL, 0, 0)
            time.sleep(1.5)
        ended = p.ended()
        said(bool(got) and ended is None, what, f'ended with {ended:#x}' if ended is not None else f'nothing opened; there are {list(windows(p.pid))}')
    finally:
        p.stop()


def icon(button):
    return lambda h: user.PostMessageW(h, ICON, 0, button)


def start_with_windows(h):
    """the icon's window, and its line for starting with Windows, twice: on and off"""
    icon(LEFT)(h)
    for _ in range(100):
        t = user.FindWindowW('JJTepsi', None)
        if t:
            break
        time.sleep(0.1)
    user.PostMessageW(t, COMMAND, line_of_start(), 0)
    time.sleep(1)
    user.PostMessageW(user.GetDlgItem(t, line_of_start()), KEY_DOWN, ENTER, 0)  # Enter on a line presses that line


def started_again(h):
    """a second start of the same file: it says so to the first one and ends by itself, with 0. A second start that crashes says nothing"""
    p = start()
    code = p.ended(20000)
    if code is None:
        p.stop()
    said(code == 0, 'a second start ends by itself', 'it goes on' if code is None else f'ended with {code:#x}')


def line_of_start():
    text = ''.join(f.read_text(encoding='utf-8') for f in pathlib.Path(__file__).parent.glob('*.h'))
    return int(re.search(r'\bKT_BAS = (\d+)', text)[1]) + 10


MENU, NETWORK, ROOM, ICON_WINDOW = '#32768', 'JJDurum', 'JJOda', 'JJTepsi'


def clicks():
    trial('right click on a line: the menu', lambda h: click(h, True), [MENU])
    trial('right click on the middle: the menu', lambda h: click(h, True, True), [MENU])
    trial('click on the middle: the state of the network', lambda h: click(h, False, True), [NETWORK] if mouse else [NETWORK, ROOM])
    trial('click on a colour: its room', lambda h: click(h, False), [ROOM] if mouse else [NETWORK, ROOM])
    trial('right click on the icon: the menu', icon(RIGHT), [MENU])
    trial('click on the icon: its window', icon(LEFT), [ICON_WINDOW])
    trial('the program is started again: the same window', started_again, [ICON_WINDOW])
    if check_build:
        trial('start with Windows, on and off', start_with_windows, [ICON_WINDOW])
        text = (work / 'jj-gunluk.txt').read_text(encoding='utf-8', errors='replace')
        wrote = len(re.findall(r'(?:acilista baslama|start with Windows): .* 0$', text, re.M))
        said(wrote == 2, 'and Windows took both', f'{wrote}')


if __name__ == '__main__':
    clicks()
    print('every click went well' if not bad else f'{bad} clicks did not')
    shutil.rmtree(work, ignore_errors=True)
    sys.exit(bool(bad))
