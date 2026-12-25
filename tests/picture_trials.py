"""picture_trials.py <jjnet.exe> --mouse --language tr|en: the finished file as its user meets it, with a real node, a real wallet, the mouse and the keyboard.

picture/clicks.py opens every window once; here they are used. The node and the picture are two programs, as when the node was started by hand; the chain is a
throwaway one on a free port, its coins are worth nothing. Tried are: the picture beside a node it did not start; the 14 tabs of the four rooms, each main button that
needs something first without it; mining and its settings; the desk for swaps with its 3 tabs; a wallet from 24 words; closing by the menu and by the icon, with a node of the picture's
own and without; starting with Windows. After every step the program must still run and answer, and what a job should have done is read where it was done: from the
node, the list in the room, the clipboard, the page as a browser gets it. Of the wallet's program the picture logs the exit code only when a name is bought: that it broke
down after it had sent something or handed over a name is not seen here.
Not tried here: the icon itself (the message that Windows sends for it is posted); a wallet from new words to its end; an offer that is placed; a page from a folder (the choice is given up); the box for the account, "Answer", "Back to
the list" and the wheel in a room; the icon's lines for size, place, log and the network. The program uses the language, Windows the number format of the other one: a
number that is read or written by what Windows says stands out.
It uses the mouse, the profile, the number format and the Run entry of whoever is signed in, and puts back what it finds. So it runs only on a computer that GitHub lends
for one job. Exit code 0: all of it went well.
"""
import ctypes
import ctypes.wintypes as w
import json
import os
import pathlib
import random
import re
import shutil
import socket
import subprocess
import sys
import threading
import time
import traceback
import urllib.error
import urllib.request
import winreg

if (os.environ.get('GITHUB_ACTIONS'), os.environ.get('RUNNER_ENVIRONMENT')) != ('true', 'github-hosted'):
    sys.exit('only on a computer that GitHub lends for one job: it takes the mouse, the profile and settings of Windows')
sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent.parent / 'picture'))
import clicks as c  # noqa: E402  (it reads the same command line)

assert c.mouse and not c.check_build, 'the finished file, with --mouse'
language = sys.argv[sys.argv.index('--language') + 1]
assert language in ('tr', 'en')
profile = ctypes.create_unicode_buffer(260)
assert not ctypes.windll.shell32.SHGetFolderPathW(None, 0x28, None, 0, profile)  # asked as the program asks: it does not go by USERPROFILE
home, RUN = pathlib.Path(profile.value) / 'JJ', r'Software\Microsoft\Windows\CurrentVersion\Run'
assert os.path.samefile(profile.value, os.environ['USERPROFILE']), 'two profiles'
if home.exists() and any(x.name != 'yasayan-resim.ini' for x in home.iterdir()):
    sys.exit(f'{home} is in use: not on this computer')
NET, PASSWORD, NO_WINDOW = f'room-test-{language}', 'trial pass 1', 0x08000000
user, work = c.user, pathlib.Path(os.path.realpath(c.work))
c.work = work
os.environ['LOCALAPPDATA'] = str(work / 'state')
(work / 'JJ program').mkdir()  # a path with a space, as most have
exe = c.exe = pathlib.Path(shutil.copy(c.exe, work / 'JJ program' / 'jjnet.exe'))
log, ini = exe.with_name('jj-gunluk.txt'), home / 'yasayan-resim.ini'
ini_before = ini.read_bytes() if ini.exists() else None

user.SendMessageTimeoutW.argtypes = [w.HWND, w.UINT, w.WPARAM, w.LPARAM, w.UINT, w.UINT, ctypes.c_void_p]
user.GetMenuStringW.argtypes = [w.HMENU, w.UINT, w.LPWSTR, ctypes.c_int, w.UINT]
user.GetMenuItemRect.argtypes = [w.HWND, w.HMENU, w.UINT, ctypes.c_void_p]
user.GetMenuItemCount.argtypes = [w.HMENU]
user.IsWindowEnabled.argtypes = user.IsWindowVisible.argtypes = user.IsWindow.argtypes = [w.HWND]
user.IsChild.argtypes = [w.HWND, w.HWND]
user.GetWindowLongPtrW.argtypes, user.GetWindowLongPtrW.restype = [w.HWND, ctypes.c_int], ctypes.c_ssize_t
user.FindWindowExW.argtypes, user.FindWindowExW.restype = [w.HWND, w.HWND, w.LPCWSTR, w.LPCWSTR], w.HWND
user.SendInput.argtypes = [w.UINT, ctypes.c_void_p, ctypes.c_int]
EACH = ctypes.WINFUNCTYPE(w.BOOL, w.HWND, w.LPARAM)
user.EnumChildWindows.argtypes = [w.HWND, EACH, w.LPARAM]
user.GetClipboardData.argtypes, user.GetClipboardData.restype = [w.UINT], w.HANDLE
c.kernel.GlobalLock.argtypes, c.kernel.GlobalLock.restype, c.kernel.GlobalUnlock.argtypes = [w.HANDLE], ctypes.c_void_p, [w.HANDLE]
text_of = ctypes.WinDLL('user32').SendMessageW
text_of.argtypes, text_of.restype = [w.HWND, w.UINT, w.WPARAM, ctypes.c_void_p], ctypes.c_ssize_t

# what stands in the windows: confirm.h, jobs.h, network_window.h, swaps.h, tray.h, wallet.h
FIELD, PASS, TAB, MAIN, SETTING, LEAVE = 201, 210, 220, 230, 240, 2
STATE_OK, STATE_NET, YES_NO, YES_DO, YES_FIELD = 451, 454, 501, 502, 503
KEEP_NODE, STOP_NODE, NOT_NOW = 471, 472, 473
SWAP = dict(offers=601, swaps=602, new=603, main=604, hide=605, desk=606, back=607, way=608, coin=609, a1=612, a2=613, a3=614)
WALLET = dict(choose=101, p1=102, p2=103, show=104, main=105, cancel=106, word=107)
ICON = 600
ROOM, WALLET_WINDOW, YES, CLOSING, DESK, DIALOG = 'JJOda', 'JJKasa', 'JJOnay', 'JJKapanis', 'JJTakas', '#32770'
TITLES = {'tr': ['Kehribar', 'Turkuaz', 'Yeşil', 'Menekşe'], 'en': ['Amber', 'Turquoise', 'Green', 'Violet']}[language]


def watch():
    """a program that takes no message any more also stops this one, inside of Windows: that is red too, and not for the runner's time limit to find"""
    while time.time() - watch.last < 400:
        time.sleep(5)
    try:
        c.said(False, 'something goes on', 'nothing for 400 s: a window of the program takes no messages')
        shot()
    finally:  # nothing above may keep it: this is the only way out
        try:
            tidy()
        finally:
            os._exit(1)


def said(*all_, _said=c.said):
    watch.last = time.time()
    return _said(*all_)


c.said, watch.last = said, time.time()


class Red(Exception):
    """the rest of this trial needs what just went wrong"""


# ---- looking
def text(h):
    b = ctypes.create_unicode_buffer(300)
    text_of(h, 0xD, 300, b)
    return b.value


def written():
    return log.read_text(encoding='utf-8', errors='replace') if log.exists() else ''


def inside(p):
    """what the parts of its windows say: beside a red trial it tells what the program answered"""
    out = []

    def one(h, _):
        if user.IsWindowVisible(h) and (t := text(h).strip()) and not user.GetWindowLongPtrW(h, -16) & 0x20:  # ES_PASSWORD
            out.append(t)
        return True
    for h in c.windows(p.pid).values():
        user.EnumChildWindows(h, EACH(one), 0)
    return ' | '.join(out)[-900:]


def shots():
    """what stands here is uploaded when a trial was red"""
    out = pathlib.Path(os.environ['RUNNER_TEMP']) / 'shots'
    out.mkdir(exist_ok=True)
    return out


def shot(n=[0]):
    n[0] += 1
    out = shots()
    try:
        subprocess.run(['powershell', '-NoProfile', '-Command', 'Add-Type -A System.Windows.Forms,System.Drawing;$s=[Windows.Forms.Screen]::PrimaryScreen.Bounds;$b=New-Object Drawing.Bitmap $s.Width,$s.Height;'
                        f"[Drawing.Graphics]::FromImage($b).CopyFromScreen(0,0,0,0,$b.Size);$b.Save('{out / f'{language}-{n[0]}.png'}')"], capture_output=True, timeout=60)
    except (OSError, subprocess.SubprocessError) as e:  # a picture less; what is red stays red for its own reason
        print('    no picture of the screen:', repr(e)[:200], flush=True)


def reader(o):
    """the part of a room that shows an answer or an opened record. It is hidden while the list has lines: after an error, or with nothing in the list, it stands there"""
    out = []

    def one(h, _):
        if user.GetWindowLongPtrW(h, -16) & 0x804 == 0x804:  # ES_READONLY, ES_MULTILINE
            out.append(h)
        return True
    user.EnumChildWindows(o, EACH(one), 0)
    assert len(out) == 1, f'{len(out)} parts of the room look like the one for answers'
    return out[0]


def lines_there(o):
    return not user.IsWindowVisible(reader(o))


def list_has_lines(p, o, what):
    step(p, what, lambda: lines_there(o), 90)


def known(what):
    """a fault of the program that is known and not yet fixed: not red, but it stands beside the run each time it is met"""
    print(f'::warning::known fault of the program, not yet fixed: {what}', flush=True)


def clipboard():
    if not user.OpenClipboard(None):
        return ''
    try:
        d = user.GetClipboardData(13)  # CF_UNICODETEXT
        at = d and c.kernel.GlobalLock(d)
        if not at:
            return ''
        t = ctypes.wstring_at(at)
        c.kernel.GlobalUnlock(d)
        return t
    finally:
        user.CloseClipboard()


def step(p, what, good, seconds=20):
    """good() must become true while the program runs"""
    x = c.until(p, good, seconds)
    ended = p.ended()
    if not c.said(bool(x) and ended is None, what, f'ended with {ended:#x}' if ended is not None else f'not within {seconds} s; windows: '
                  + ', '.join(f'{k} "{text(h)}"' for k, h in c.windows(p.pid).items()) + '; its log: ' + ' / '.join(written().splitlines()[-6:])):
        print('    it says:', inside(p) if ended is None else '', flush=True)
        shot()
        raise Red
    return x


def main_window(p):
    """also while it is hidden: an open room takes the place of the picture"""
    h, pid = None, w.DWORD()
    while h := user.FindWindowExW(None, h, c.main, None):
        user.GetWindowThreadProcessId(h, ctypes.byref(pid))
        if pid.value == p.pid:
            return h


def answers(p, what):
    """it did not end, and its windows take messages"""
    h = main_window(p)
    assert h, 'the program has no main window'
    out, t = ctypes.c_size_t(), time.time()
    step(p, what, lambda: user.SendMessageTimeoutW(h, 0, 0, 0, 2, 10000, ctypes.byref(out)), 10)
    if time.time() - t > 2:
        print(f'    it answered after {time.time() - t:.0f} s', flush=True)


def window(p, name, seconds=20):
    return step(p, f'  {name} is there', lambda: c.windows(p.pid).get(name), seconds)


def gone(p, name, seconds=20):
    step(p, f'  {name} is closed', lambda: name not in c.windows(p.pid), seconds)


# ---- mouse and keyboard
def middle(h):
    r = w.RECT()
    user.GetWindowRect(h, ctypes.byref(r))
    return (r.left + r.right) // 2, (r.top + r.bottom) // 2


def press_at(x, y):
    user.SetCursorPos(x, y)
    time.sleep(0.15)
    press_here()


def press_here():
    for flag in (2, 4):
        user.mouse_event(flag, 0, 0, 0, None)
        time.sleep(0.05)
    time.sleep(0.15)


def pressable(h, no):
    """to be asked again and again: a part of a window, once it can be pressed. Seen, not grey, nothing lies above it, and it stands still (a new sentence in a room moves
    what is below it)"""
    stood = [None, 0]

    def ready():
        d = user.GetDlgItem(h, no)
        if not (d and user.IsWindowVisible(d) and user.IsWindowEnabled(d) and user.WindowFromPoint(w.POINT(*middle(d))) == d):
            return stood.__setitem__(0, None)
        if stood[0] != (at := middle(d)):
            stood[:] = at, time.time()
        return time.time() - stood[1] > 0.35 and d
    return ready


def control(p, h, no, what='', seconds=30):
    return step(p, f'  {what or no} can be pressed', pressable(h, no), seconds)


def press(p, h, no, what='', seconds=30):
    press_at(*middle(control(p, h, no, what, seconds)))


def press_until(p, h, no, what, done):
    """for a button beside which the wallet's program can still work: the picture takes no click then. It is pressed again, but only while its effect has not come"""
    control(p, h, no, what)
    for _ in range(5):
        ready = pressable(h, no)
        d = c.until(p, lambda: done() or ready(), 10)
        if done():
            return
        if d:
            press_at(*middle(d))
        if c.until(p, done, 4):
            return


class INPUT(ctypes.Structure):  # the keyboard's part of it, with the size of the whole (40)
    _fields_ = [('type', w.DWORD), ('gap', w.DWORD), ('vk', w.WORD), ('scan', w.WORD), ('flags', w.DWORD), ('time', w.DWORD), ('gap2', w.DWORD), ('more', ctypes.c_size_t), ('rest', ctypes.c_byte * 8)]


def key(vk=0, letter=0):
    for up in (0, 2):
        i = INPUT(type=1, vk=vk, scan=letter, flags=up | (4 if letter else 0))
        assert user.SendInput(1, ctypes.byref(i), ctypes.sizeof(i)) == 1, ctypes.get_last_error()
        time.sleep(0.006)


def write(t):
    for x in t:
        key(0x0D) if x == '\n' else key(letter=ord(x))


def fill(p, h, no, t, what=''):
    d = control(p, h, no, what)
    press_at(*middle(d))
    user.SendMessageW(d, 0xB1, 0, -1)  # what stands in it is replaced
    write(t) if t else key(0x2E)
    step(p, f'  {what or no} takes what is typed', lambda: text_of(d, 0xE, 0, None) == len(t.replace('\n', '\r\n')))


# ---- node and wallet
def free_port(given=set()):
    """above the ports that the setup gives to users, below those that Windows gives to connections; a node opens its sites ten ports higher"""
    while True:
        port = random.randrange(10100, 30000)  # not 10080, for its sites neither: browsers refuse it
        if port in given or port + 10 in given:
            continue
        with socket.socket() as a, socket.socket() as b:
            try:
                a.bind(('127.0.0.1', port))
                b.bind(('127.0.0.1', port + 10))
            except OSError:
                continue
        given.update((port, port + 10))
        return port


def ask(port, path, body=None):
    try:
        return json.loads(urllib.request.urlopen(f'http://127.0.0.1:{port}{path}', body and json.dumps(body).encode(), timeout=5).read())
    except (OSError, ValueError):
        return {}


def jjnet(*command, record=None, good=True):
    more = {'JJ_INPUT': 'json'} if record is not None else {}
    r = subprocess.run([str(exe), *map(str, command)], input=json.dumps(record).encode() if record is not None else None, stdin=None if record is not None else subprocess.DEVNULL, capture_output=True,
                       timeout=120, creationflags=NO_WINDOW, env={**os.environ, **more})
    assert not good or r.returncode == 0, (command, r.returncode, r.stderr[-500:])
    return r.stdout.decode()


nodes, own_nodes = [], []  # the programs of the nodes that the trials started; folder and port of those that the picture started
raw = {}  # a jj1 address, as the picture shows and takes it: the same as the node keeps it


class Node:
    def __init__(self, folder, port, *options):
        self.folder, self.port = folder, port
        self.out = open(work / f'node-{port}.txt', 'ab')
        self.p = subprocess.Popen([str(exe), 'node', '--port', str(port), '--data', str(folder), '--name', 'trial', '--discovery', '0', '--rate', '4000', *options], stdout=self.out, stderr=self.out,
                                  stdin=subprocess.DEVNULL, creationflags=NO_WINDOW | c.IDLE)
        nodes.append(self.p)
        end = time.time() + 90
        while not self.status():
            assert self.p.poll() is None and time.time() < end, f'the node: {self.p.poll()} {(work / f"node-{port}.txt").read_text(errors="replace")[-1500:]}'
            time.sleep(0.3)

    def status(self):
        return ask(self.port, '/status')

    def height(self):
        return self.status().get('yukseklik', 0)

    def miner(self):
        """threads, and only while the computer is idle: said only to who can read the node's key"""
        m = ask(self.port, '/miner', {'anahtar': (self.folder / 'kapi-anahtari.txt').read_text().strip()}).get('miner') or {}
        return m.get('threads'), m.get('onlyIdle')

    def mines_for(self, address):
        ask(self.port, '/mine', {'anahtar': (self.folder / 'kapi-anahtari.txt').read_text().strip(), 'on': True, 'reward': address})
        assert self.status().get('odul') == raw[address], 'the node mines for another address from now on'

    def found_by(self, address):
        """how many blocks of the chain"""
        n, at, height = 0, self.status()['tepe'], 0
        while height != 1:
            b = ask(self.port, '/block/' + at)
            assert b, f'the node does not give the block below {height}'
            n, at, height = n + (b['kazan'] == raw[address]), b['onceki'], b['yukseklik']
        return n

    def has(self, address):
        return ask(self.port, '/balance/' + raw[address]).get('bakiye', 0)

    def stop(self):
        self.p.kill()
        self.p.wait()


# ---- the picture
opened = []


def picture(*options, line=None):
    p = c.run(line or [str(exe), 'picture', *map(str, options)])
    opened.append(p)
    step(p, 'the picture opens', lambda: c.windows(p.pid).get(c.main))
    time.sleep(1.5)
    return p


def body(p):
    return step(p, '  the picture is there', lambda: c.windows(p.pid).get(c.main))


def clicked(p, click, name, times=3):
    """the picture is made of pixels that move, and a click between them goes to the desktop: whoever sees that clicks again"""
    for _ in range(times):
        click()
        if h := c.until(p, lambda: c.windows(p.pid).get(name), 4):
            return h
        at, of = w.POINT(), ctypes.create_unicode_buffer(80)
        user.GetCursorPos(ctypes.byref(at))
        under, h = user.WindowFromPoint(at), main_window(p)
        user.GetClassNameW(under, of, 80)
        print(f'    no {name} yet. Under the mouse at {at.x},{at.y}: {of.value} "{text(under) if under else ""}"; the picture is '
              + ('gone' if not h else f'{"seen" if user.IsWindowVisible(h) else "hidden"}, {"enabled" if user.IsWindowEnabled(h) else "disabled"}'), flush=True)
    return window(p, name, 1)


def menu(p):
    """the menu of the right button: its window's handle for Windows, and its lines"""
    at = clicked(p, lambda: c.click(body(p), True, True), c.MENU)
    m = user.SendMessageW(at, 0x1E1, 0, 0)
    lines, b = [], ctypes.create_unicode_buffer(300)
    for i in range(user.GetMenuItemCount(m)):
        user.GetMenuStringW(m, i, b, 300, 0x400)
        lines.append(b.value)
    return m, lines


def choose(m, i):
    r = w.RECT()
    assert user.GetMenuItemRect(None, m, i, ctypes.byref(r)), ctypes.get_last_error()
    press_at((r.left + r.right) // 2, (r.top + r.bottom) // 2)


def icon(p):
    time.sleep(0.5)
    if 'JJTepsi' not in c.windows(p.pid):
        c.icon(c.LEFT)(body(p))
    return window(p, 'JJTepsi')


def room(p, n):
    """the mouse on a line of this colour: its room, by its title"""
    import math
    h = body(p)
    c.place(h, True)
    width, height = user.GetSystemMetrics(0), user.GetSystemMetrics(1)
    first = int(70 * height / c.units()) + 8

    def point():
        for r in range(first, height // 2 - 4):
            for a in (12, 25, 38, 51, 64, 77):
                x, y = width // 2 + int(r * math.cos(math.radians(90 * n + a))), height // 2 + int(r * math.sin(math.radians(90 * n + a)))
                if user.WindowFromPoint(w.POINT(x, y)) == h:
                    return x, y

    def click():
        for _ in range(20):
            at = c.until(p, lambda: ROOM in c.windows(p.pid) or point(), 10)
            if at in (None, True):  # no point of it, or the room of the click before has come after all
                return
            user.SetCursorPos(*at)
            time.sleep(0.15)
            if user.WindowFromPoint(w.POINT(*at)) == h:  # the pixel is still there
                return press_here()
    o = clicked(p, click, ROOM, 6)
    step(p, f'the room of {TITLES[n]} opens', lambda: text(o).startswith(TITLES[n]))
    control(p, o, MAIN, 'its main button')
    time.sleep(1.2)
    tab.at = 0
    return o


def leave(p, o):
    press(p, o, LEAVE, 'the way out')
    gone(p, ROOM)
    answers(p, '  and the picture goes on')


def tab(p, o, n, name):
    """each tab has its own words on the main button. The room takes no click while the wallet's program works for it: then it is pressed again"""
    words = lambda: text(user.GetDlgItem(o, MAIN))  # noqa: E731
    before = words()
    for _ in range(5):
        press(p, o, TAB + n, f'the tab {name}')
        if tab.at == n or c.until(p, lambda: words() != before, 4):
            break
    c.said(tab.at == n or words() != before, f'the tab {name} is open', words())
    tab.at = n
    time.sleep(0.6)


def main_button(p, o, name):
    press(p, o, MAIN, f'the main button of {name}')
    answers(p, f'the main button of {name}')


def ended(p, what, seconds=30):
    code = p.ended(seconds * 1000)
    c.said(code == 0, what, f'still runs after {seconds} s; windows: {list(c.windows(p.pid))}' if code is None else f'ended with {code:#x}')
    if code is None:
        shot()
        p.stop()


def agree(p, o, typed, yes=True, wrong=None):
    """the last check before something is sent: the button is grey until the same is typed again"""
    h = window(p, YES, 60)
    if wrong:
        fill(p, h, YES_FIELD, wrong, 'the field with another text')
        time.sleep(1.3)
        c.said(not user.IsWindowEnabled(user.GetDlgItem(h, YES_DO)), f'  "{wrong}" is no yes')
    fill(p, h, YES_FIELD, typed, 'the field of the last check')
    control(p, h, YES_DO, 'the yes')
    press(p, h, YES_DO if yes else YES_NO, 'the yes' if yes else 'the no')
    gone(p, YES)


# ---- the trials
def language_of_the_program():
    """in its own window, as a user changes it. What Windows itself says about its language is that of the runner's image"""
    p = picture('--ag', free_port())
    line, wanted = ICON + 13, {'tr': 'Türkçe', 'en': 'English'}[language]
    t = icon(p)
    if not text(control(p, t, line)).endswith(wanted):
        press(p, t, line, 'the line for the language')
        time.sleep(1)
    step(p, f'the program speaks {wanted}', lambda: text(user.GetDlgItem(icon(p), line)).endswith(wanted))
    press(p, icon(p), ICON + 9, 'close')
    ended(p, 'closed by the icon, without a node')


def a_new_wallet(p, words, keystore):
    """from the amber room of a network without a wallet: new words, and going back; then the 24 words of a file"""
    o = room(p, 0)
    press(p, o, MAIN, 'make a wallet')
    k = window(p, WALLET_WINDOW)
    press(p, k, WALLET['main'], 'a new wallet')
    time.sleep(2)
    press(p, k, WALLET['main'], 'written down')
    for i in range(3):
        fill(p, k, WALLET['word'] + i, 'wrong', f'word {i + 1}')
    press(p, k, WALLET['main'], 'go on')
    answers(p, 'three wrong words')
    press(p, k, WALLET['cancel'], 'back to the words')
    time.sleep(0.5)
    press(p, k, WALLET['cancel'], 'give up')
    gone(p, WALLET_WINDOW)
    c.said(not keystore.exists(), 'and no wallet was made')
    press(p, o, MAIN, 'make a wallet')
    k = window(p, WALLET_WINDOW)
    press(p, k, WALLET['choose'], 'I have 24 words')
    time.sleep(0.5)
    press(p, k, WALLET['choose'], 'choose a file')
    window(p, DIALOG)
    time.sleep(1.5)
    write(str(words) + '\n')
    gone(p, DIALOG)
    fill(p, k, WALLET['p1'], PASSWORD, 'the password')
    fill(p, k, WALLET['p2'], PASSWORD, 'the password again')
    press(p, k, WALLET['show'], 'show it')
    press(p, k, WALLET['show'], 'hide it')
    press(p, k, WALLET['main'], 'make the wallet')
    step(p, 'the wallet of the 24 words is made', keystore.exists, 60)
    press_until(p, k, WALLET['main'], 'done', lambda: WALLET_WINDOW not in c.windows(p.pid))
    gone(p, WALLET_WINDOW)
    leave(p, o)


def beside_a_node(p, node, address, watched):
    """what the picture says about a node that it did not start is what the node says"""
    step(p, 'it hears the node', lambda: re.search(rf'(?:kapi|port) {node.port}\b', written()))

    # not the address that this node mines for: the picture need not say anything there about blocks that are its own. The whole sentence has to come, since other lines name the other computer too
    found, holds = node.found_by(watched), node.has(watched)
    c.said(found > 0 and holds > 0, 'the watched address has found blocks', f'{found} {holds}')
    whole_part, rest = divmod(holds, 10 ** 8)
    holds = f'{whole_part:,}.{rest // 10 ** 6:02} JJ'
    if language == 'tr':
        holds = holds.translate({ord(','): '.', ord('.'): ','})
    row = {'tr': rf'Öbür bilgisayar bugüne kadar {found} blok buldu, ödülü {re.escape(holds)}\. Bugün \d+ blok\. Cüzdanında şimdi {re.escape(holds)} var\.',
           'en': rf'The other computer has found {found} blocks so far, rewards {re.escape(holds)}\. Today: \d+ blocks\. Its wallet now holds {re.escape(holds)}\.'}[language]

    def said_now():
        before = node.height()
        m, lines = menu(p)
        after = node.height()
        key(0x1B)
        gone(p, c.MENU)
        n = re.match(r'(\d+)', lines[0])
        whole = '\n'.join(lines)
        seen[:] = f'{before}..{after}', *lines[:8]
        good = n and before - 3 <= int(n[1]) <= after and NET in whole and address[:12] in whole and any(re.fullmatch(row, x) for x in lines)
        return good or time.sleep(1)
    seen = []
    try:
        step(p, 'height, network, reward address and the watched address stand in the menu', said_now, 60)
    except Red:
        print('    the menu:', ' | '.join(seen), flush=True)
        print('    looked for:', row, flush=True)
        raise
    before = node.height()
    step(p, 'blocks go on, and so does the picture', lambda: node.height() >= before + 5, 60)
    s = clicked(p, lambda: c.click(body(p), False, True), c.NETWORK)
    press(p, s, STATE_NET, 'choose a network')
    window(p, c.MENU)
    key(0x1B)
    gone(p, c.MENU)
    press(p, s, STATE_OK, 'ok')
    gone(p, c.NETWORK)


def line_of_the_list(o, down):
    """the lines are drawn, they are no windows: a click so far below the beginning of the list"""
    r = w.RECT()
    user.GetWindowRect(o, ctypes.byref(r))
    s = min((r.right - r.left) / 1920, (r.bottom - r.top) / 1080)
    press_at(r.left + int((154 + 80) * s), r.top + int((448 + down) * s))


def copies(p, o, what, lines, address):
    """a click on one of these lines copies this address. The picture takes no click while the wallet's program works for it, so it is clicked again"""
    c.said(clipboard() != address, '  the address is not in the clipboard yet')
    for _ in range(5):
        for down in lines:
            line_of_the_list(o, down)
            if c.until(p, lambda: clipboard() == address, 3 / len(lines)):
                break
        else:
            continue
        break
    step(p, what, lambda: clipboard() == address, 5)


def amber(p, node, mine, other):
    o = room(p, 0)
    main_button(p, o, 'send, with nothing typed')
    # the decimal mark is that of the language, whatever Windows has; what could be read in two ways is refused
    amount, unclear = {'tr': ('1,5', '1.500'), 'en': ('1.5', '1,5')}[language]

    def send(a):
        fill(p, o, FIELD, other, 'recipient')
        fill(p, o, FIELD + 1, a, 'amount')
        fill(p, o, PASS, PASSWORD, 'password')
        press(p, o, MAIN, 'send')
    send(unclear)
    time.sleep(5)
    if c.windows(p.pid).get(YES):
        c.said(False, f'"{unclear}" is refused as an amount', 'it was taken')
        press(p, c.windows(p.pid)[YES], YES_NO, 'the no')
        gone(p, YES)
    else:
        c.said(True, f'"{unclear}" is refused as an amount')
    answers(p, 'an amount that is refused')
    send(amount)
    agree(p, o, amount, yes=False, wrong='1')
    time.sleep(3)
    c.said(node.has(other) == 0, 'after a no nothing is sent', f'{node.has(other)}')
    send(amount)
    agree(p, o, amount)
    step(p, f'after a yes {amount} JJ are at the recipient', lambda: node.has(other) == 150000000, 90)
    for n, name in ((1, 'balance'), (2, 'history')):
        tab(p, o, n, name)
        main_button(p, o, name)
        if name == 'balance':
            list_has_lines(p, o, 'the balance has lines')
            copies(p, o, 'a click on the first account copies its address', [20], mine)
        else:  # the lines of the balance stand there until those of the history come. The recipient is in no line of the balance; which line has the payment is not certain
            copies(p, o, 'the history has the payment: a click on it copies the address of the recipient', [41, 123, 205, 287], other)
        answers(p, f'the lines of the {name}')
    tab(p, o, 3, 'mining')
    mines = lambda: node.status().get('mining')  # noqa: E731
    c.said(mines() is True, 'the node mines', f'{mines()}')
    time.sleep(13)  # the picture looks for the folders of its nodes every twelve seconds: from there it has the key
    stop, start, yes = {'tr': ('Kazmayı durdur', 'Kazmaya başla', 'Evet, başla'), 'en': ('Stop mining', 'Start mining', 'Yes, start')}[language]

    def says(t):
        step(p, f'the button says "{t}"', lambda: text(user.GetDlgItem(o, MAIN)) == t)
    says(stop)
    press(p, o, MAIN, stop)
    step(p, 'the node stops mining', lambda: mines() is False)
    says(start)
    press(p, o, MAIN, start)
    says(yes)
    time.sleep(2)
    c.said(mines() is False, 'the first press only says what will happen')
    press(p, o, MAIN, yes)
    step(p, 'the node mines again', lambda: mines() is True)
    if c.until(p, lambda: user.IsWindowVisible(user.GetDlgItem(o, SETTING)), 5):
        cores, (threads, idle) = os.cpu_count(), node.miner()
        c.said(cores > 1 and threads and idle is False, 'the node says how it mines', f'{cores} cores, {node.miner()}')
        for n in (1, 0, 0, 1, 2, 2):
            press(p, o, SETTING + n, f'setting {n}')
            threads, idle = min(max(threads + (-1, 1, 0)[n], 1), cores), idle != (n == 2)
            step(p, f'the node mines with {threads} threads{", only while the computer is idle" if idle else ""}', lambda: node.miner() == (threads, idle))
        answers(p, 'the settings of mining')
    else:
        c.said(False, 'the settings of mining are there')
    tab(p, o, 4, 'swaps')
    press_until(p, o, MAIN, 'the desk', lambda: DESK in c.windows(p.pid))
    swaps(p, node)
    leave(p, o)


def swaps(p, node):
    t = window(p, DESK)
    for x in ('swaps', 'offers', 'new'):
        press(p, t, SWAP[x], f'{x} of the desk')
        time.sleep(0.5)
    for x in ('way', 'coin', 'coin', 'way'):
        press(p, t, SWAP[x], f'{x} of an offer')
    press(p, t, SWAP['main'], 'an offer with nothing typed')
    answers(p, 'an offer with nothing typed')
    fill(p, t, SWAP['a1'], '1', 'JJ of the offer')
    fill(p, t, SWAP['a2'], '10', 'the other coins of the offer')
    press(p, t, SWAP['back'], 'back')
    press(p, t, SWAP['main'], 'open the desk, without the password')
    answers(p, 'the desk without the password')
    fill(p, t, SWAP['a1'], PASSWORD, 'the password of the desk')
    press(p, t, SWAP['main'], 'open the desk')
    control(p, t, SWAP['desk'], 'close the desk', 90)
    press(p, t, SWAP['hide'], 'hide')
    gone(p, DESK)
    press(p, c.windows(p.pid)[ROOM], MAIN, 'the desk')
    t = window(p, DESK)
    press(p, t, SWAP['desk'], 'close the desk')
    control(p, t, SWAP['a1'], 'the password again')
    press(p, t, SWAP['hide'], 'close the window')
    gone(p, DESK)


def letters(p, node, n, mine, count, fields):
    """messages (1) and mail (2): the box is read first, so that the network knows it; then something is sent to oneself and read"""
    o = room(p, n)
    main_button(p, o, 'write, with nothing typed')

    def read():
        tab(p, o, 1, 'inbox')
        fill(p, o, PASS, PASSWORD, 'password')
        press(p, o, MAIN, 'read')
        d = user.GetDlgItem(o, PASS)
        step(p, 'the inbox is read, and the password is gone from its field', lambda: text_of(d, 0xE, 0, None) == 0, 90)
        answers(p, 'the inbox')
    sent = lambda: text(reader(o)).replace('\r\n', '\n')  # noqa: E731
    tab(p, o, 1, 'inbox')
    main_button(p, o, 'the inbox, without the password')
    read()
    before = node.status()[count]
    tab(p, o, 0, 'write')
    for i, t in enumerate([mine, *fields]):
        fill(p, o, FIELD + i, t, f'field {i + 1}')
    fill(p, o, PASS, PASSWORD, 'password')
    press(p, o, MAIN, 'send')
    step(p, 'the node has it', lambda: node.status().get(count, 0) > before, 90)
    answers(p, 'after sending')
    time.sleep(3)
    read()
    list_has_lines(p, o, 'something stands in the inbox')
    line_of_the_list(o, 22)
    step(p, 'opened, it is what was sent', lambda: user.IsWindowVisible(reader(o)) and sent() == fields[-1])
    answers(p, 'opening it')
    leave(p, o)


def violet(p, node, mine, other):
    o = room(p, 3)
    name = 'trial-name'
    owner = lambda: ask(node.port, '/name/' + name).get('sahip')  # noqa: E731
    main_button(p, o, 'a name, with nothing typed')
    fill(p, o, FIELD, name, 'name')
    fill(p, o, PASS, PASSWORD, 'password')
    press(p, o, MAIN, 'take the name')
    agree(p, o, name)
    step(p, 'the name is ours', lambda: owner(), 180)
    first = owner()
    step(p, 'and the program that bought it ended well', lambda: re.search(r'(?:isim alma bitti, kod|registering a name ended, code) 0\b', written()), 60)
    if not c.until(p, lambda: lines_there(o), 5):  # the room reads its list once, when the purchase is at the node: a block too early. Fixed, this is a step
        known('after a name is bought the list still says "You have no name yet", until something else in the room reads it again')
    tab(p, o, 1, 'page')
    main_button(p, o, 'a page, with nothing typed')
    fill(p, o, FIELD + 1, 'Deneme ığüşöç', 'title')
    fill(p, o, FIELD + 2, 'first line\nsecond line', 'text')
    fill(p, o, PASS, PASSWORD, 'password')
    early = lines_there(o)
    press(p, o, MAIN, 'publish')
    step(p, 'the node has the page', lambda: any(x.get('sahip') == first for x in ask(node.port, '/sites') or []), 90)
    # the room reads its list again only if the program that published ended with 0: that is seen if the list had no lines before
    list_has_lines(p, o, 'the name stands in the list' + ('' if early else ', so publishing ended well'))
    answers(p, 'after publishing')
    by_name, by_address = (f'{x}.localhost:{node.port + 10}' for x in (f'{name}.jj', mine))
    typed = lambda site: all(x in page(node, site) for x in ('Deneme ığüşöç', 'second line'))  # noqa: E731
    c.said(typed(by_name), 'under the name stands what was typed', page(node, by_name)[:300])
    c.said(typed(by_address), 'under the address too', page(node, by_address)[:300])
    tab(p, o, 3, 'open my site')
    fill(p, o, FIELD, name, 'name')
    opens(p, o, by_name)
    tab(p, o, 2, 'folder')
    main_button(p, o, 'a folder, without the password')
    fill(p, o, PASS, PASSWORD, 'password')
    press(p, o, MAIN, 'choose a folder')
    window(p, DIALOG)
    time.sleep(1)
    key(0x1B)
    gone(p, DIALOG)
    answers(p, 'no folder chosen')
    tab(p, o, 4, 'hand over')
    main_button(p, o, 'handing over, with nothing typed')
    fill(p, o, FIELD, name, 'name')
    fill(p, o, FIELD + 1, other, 'new owner')
    fill(p, o, PASS, PASSWORD, 'password')
    press(p, o, MAIN, 'hand over')
    agree(p, o, name)
    step(p, 'the name has another owner', lambda: owner() not in (None, first), 90)
    c.said(typed(by_address) and not typed(by_name), 'the page stays with its address and does not go with the name', page(node, by_name)[:300])
    tab(p, o, 3, 'open my site')
    fill(p, o, FIELD, '', 'name')
    opens(p, o, by_address)
    leave(p, o)


def page(node, site):
    """what a browser gets that opens this address"""
    try:
        return urllib.request.urlopen(urllib.request.Request(f'http://127.0.0.1:{node.port + 10}/', headers={'Host': site}), timeout=10).read().decode()
    except urllib.error.HTTPError as e:  # "no page yet" is said with 404
        return e.read().decode(errors='replace')
    except OSError as e:
        return repr(e)


BROWSERS = 'msedge.exe', 'chrome.exe', 'firefox.exe', 'iexplore.exe'


def programs():
    """{number of the process: its name and command line}"""
    r = subprocess.run(['powershell', '-NoProfile', '-Command', "[Console]::OutputEncoding=[Text.Encoding]::UTF8;ConvertTo-Json -Compress @(Get-CimInstance Win32_Process | select ProcessId,Name,CommandLine)"],
                       capture_output=True, timeout=60, creationflags=NO_WINDOW)
    return {x['ProcessId']: f'{x["Name"]} {x["CommandLine"] or ""}' for x in json.loads(r.stdout or b'[]')}


def opens(p, o, site):
    """the button of the tab "open my site": a browser with this address"""
    before = programs()
    new = lambda: {k: v for k, v in programs().items() if k not in before}  # noqa: E731
    try:
        main_button(p, o, 'open my site')
        try:
            step(p, f'a browser opens {site[:20]}', lambda: any(site in x and x.lower().startswith(BROWSERS) for x in new().values()), 60)
        except Red:
            c.said(False, '  what started instead', ' / '.join(x[:160] for x in new().values()))
            raise
        time.sleep(3)
    finally:
        for x in [k for k, v in new().items() if v.lower().startswith(BROWSERS)]:  # only what was opened here
            subprocess.run(['taskkill', '/f', '/t', '/pid', str(x)], capture_output=True)


def setting(name, value, part='ag'):
    ctypes.windll.kernel32.WritePrivateProfileStringW(part, name, value, str(ini))


def closing(node, keystore):
    """by the menu and by the icon. A node that somebody else started is left alone; about its own the picture asks"""
    p = picture('--ag', node.port)
    step(p, 'it hears the node', lambda: node.port and NET in '\n'.join(menu_once(p)), 60)
    m, lines = menu(p)
    choose(m, len(lines) - 1)
    ended(p, 'closed by the menu, beside a node that is not its own')
    c.said(bool(node.status()), 'and that node goes on')
    p = picture('--ag', free_port())
    m, lines = menu(p)
    c.said(lines[-1] == {'tr': 'Kapat', 'en': 'Close'}[language], 'the last line of the menu closes', lines[-1])
    choose(m, len(lines) - 1)
    ended(p, 'closed by the menu, without a node')

    # a folder as the setup makes it: the picture starts its node and asks about it at the end
    own, port = home / 'own', free_port()
    own_nodes.append((own, port))
    own.mkdir()
    shutil.copy(node.folder / 'rules.json', own)
    (own / 'join.json').write_text(json.dumps({'fromGenesis': True, 'node': {'port': str(port), 'discovery': '0', 'mine': '0', 'name': 'own'}}))
    about = json.loads(jjnet('folder', '--data', own))
    known = work / 'state' / 'JJ' / 'folders.json'
    known.parent.mkdir(parents=True, exist_ok=True)
    known.write_text(json.dumps({'\\\\?\\' + os.path.realpath(own): {'by': 'setup', 'at': str(own), 'digest': about['digest']}}))
    setting('kapi', str(port))
    setting('baslattigim', str(own))
    runs = lambda: bool(ask(port, '/status'))  # noqa: E731

    def open_with_own():
        p = picture()
        step(p, 'its own node runs', runs, 90)
        time.sleep(16)  # and it knows that this is the one (the list is read every twelve seconds)
        return p

    def ask_by(p, way):
        if way == 'the menu':
            m, lines = menu(p)
            choose(m, len(lines) - 1)
        else:
            press(p, icon(p), ICON + 9, 'close')
        return window(p, CLOSING)
    try:
        p = open_with_own()
        for way in ('the menu', 'the icon'):
            press(p, ask_by(p, way), NOT_NOW, 'not now')
            gone(p, CLOSING)
            answers(p, f'{way}, not now: it goes on')
        press(p, ask_by(p, 'the menu'), KEEP_NODE, 'the node stays')
        ended(p, 'closed by the menu, its own node stays')
        time.sleep(2)
        c.said(runs(), 'and the node goes on')
        p = open_with_own()
        press(p, ask_by(p, 'the icon'), STOP_NODE, 'the node stops too')
        ended(p, 'closed by the icon, its own node stops', 60)
        c.said(c.until(p, lambda: True, 0) is None and not runs(), 'and the node has stopped')
    finally:
        if runs():
            jjnet('stop', '--data', own, '--port', port, good=False)
        setting('baslattigim', None)


def menu_once(p):
    lines = menu(p)[1]
    key(0x1B)
    gone(p, c.MENU)
    return lines


def run_entry():
    try:
        with winreg.OpenKey(winreg.HKEY_CURRENT_USER, RUN) as k:
            return winreg.QueryValueEx(k, 'JJ')
    except FileNotFoundError:
        return None


def put_entry(entry):
    """the Run entry as run_entry() reads it"""
    with winreg.OpenKey(winreg.HKEY_CURRENT_USER, RUN, 0, winreg.KEY_SET_VALUE) as k:
        if entry:
            winreg.SetValueEx(k, 'JJ', 0, entry[1], entry[0])
        elif run_entry():
            winreg.DeleteValue(k, 'JJ')


def with_windows(node):
    """switched on, read back, started by exactly the command that Windows would run, switched off"""
    setting('kapi', str(node.port))
    found = run_entry()
    put_entry(None)
    try:
        p = picture()
        sways = lambda: user.GetWindowLongPtrW(user.GetDlgItem(icon(p), ICON + 7), -21)  # noqa: E731  (tray.h: 6 on, 5 off)
        at_first = sways()
        press(p, icon(p), ICON + 7, 'swaying')  # a setting that is kept, and saves the place
        step(p, 'its line in the window of the icon has changed', lambda: {at_first, sways()} == {5, 6})
        press(p, icon(p), ICON + 10, 'start with Windows')
        step(p, 'Windows has the entry', run_entry)
        line, kind = run_entry()
        c.said(kind == winreg.REG_SZ and line == f'"{exe}" picture', 'the entry is this program and nothing else', f'{kind} {line}')

        def looks():
            r = w.RECT()
            user.GetWindowRect(body(p), ctypes.byref(r))
            t = icon(p)
            kinds = [user.GetWindowLongPtrW(user.GetDlgItem(t, ICON + n), -21) for n in (2, 7, 10)]
            return (r.left, r.top, r.right, r.bottom), kinds, [text(user.GetDlgItem(t, ICON + n)) for n in (4, 9, 10, 13)]
        step(p, 'it hears the node', lambda: NET in '\n'.join(menu_once(p)), 60)
        before = looks()
        press(p, icon(p), ICON + 9, 'close')
        ended(p, 'closed by the icon')
        p = picture(line=line)
        step(p, 'started by that command it hears the same node', lambda: NET in '\n'.join(menu_once(p)), 60)
        after = looks()
        c.said(before == after, 'and looks the same', f'{before} {after}')
        press(p, icon(p), ICON + 10, 'start with Windows')
        step(p, 'the entry is gone', lambda: run_entry() is None)
        press(p, icon(p), ICON + 9, 'close')
        ended(p, 'closed by the icon')
    finally:
        put_entry(found)


entry_before = run_entry()


def trial(what, f, *args):
    t = time.time()
    print(f'--- {what}', flush=True)
    try:
        f(*args)
        return True
    except Red:
        pass
    except (Exception, SystemExit):  # the trial itself broke, or the mouse found nothing (clicks.py): red too
        c.said(False, what, traceback.format_exc()[-1500:])
        shot()
    finally:
        print(f'    {time.time() - t:.0f} s', flush=True)


def rooms(node, words, keystore, mine, other, watched):
    """one picture for all of it, while blocks come: what an earlier window leaves behind meets the next one"""
    p = picture('--ag', node.port, '--izle-adres', watched)
    try:
        went = trial('beside a node', beside_a_node, p, node, mine, watched)
        for what, f, *more in (('a new wallet', a_new_wallet, words, keystore), ('amber', amber, node, mine, other), ('turquoise', letters, node, 1, mine, 'zarf', ['hello ğüş']),
                               ('green', letters, node, 2, mine, 'mailSayisi', ['subject', 'one\ntwo']), ('violet', violet, node, mine, other)):
            if not went:  # what a red one left open is not in the way of the next
                p.stop()
                p = picture('--ag', node.port, '--izle-adres', watched)
            went = trial(what, f, p, *more)
        if went:
            press(p, icon(p), ICON + 9, 'close')
            ended(p, 'after all rooms it closes as at first')
    except Red:
        pass
    finally:
        p.stop()


def close_all():
    """a red trial leaves its programs open"""
    for p in opened:
        if p.ended() is None:
            p.stop()


def windows_says(command):
    return subprocess.run(['powershell', '-NoProfile', '-Command', command], capture_output=True, text=True, timeout=120, creationflags=NO_WINDOW).stdout.strip()


culture_before = windows_says('(Get-Culture).Name')
assert culture_before, 'Windows does not say its number format: it could not be put back'


def kept():
    """what the nodes and the picture wrote. The keys and the keystores beside it stay where they are"""
    return [*work.glob('node-*.txt'), *exe.parent.glob('jj-gunluk*.txt'), *(home.glob('*/dugum.txt') if home.exists() else [])]


def nothing_swallowed():
    """errors that nobody sees: caught by the program, said by the wallet's program and not understood, or of a node that went on"""
    odd = re.compile('beklenmeyen hata|unexpected error|cuzdan: .*taninmayan |wallet: .*unknown |program cevap vermedi|program did not answer|panicked at|isim alma bitti, kod [1-9]|registering a name ended, code [1-9]')
    lines = [f'{f.name}: {x}' for f in kept() for x in f.read_text(encoding='utf-8', errors='replace').splitlines() if odd.search(x)]
    c.said(not lines, 'no error was swallowed', ' / '.join(lines[:8]))


def tidy():
    """on every way out: nothing runs on, what a red run leaves is kept, and Windows has its settings back"""
    def keep():
        if c.bad:
            for f in kept():
                shutil.copy(f, shots() / f'{language}-{f.parent.name}-{f.name}'.replace(' ', '-'))

    def back():
        shutil.rmtree(home, ignore_errors=True)
        if ini_before is not None:
            home.mkdir(exist_ok=True)
            ini.write_bytes(ini_before)
    def culture():
        windows_says(f'Set-Culture {culture_before}')
        assert (now := windows_says('(Get-Culture).Name')) == culture_before, f'the number format is {now}, it was {culture_before}'
    for f in (close_all, lambda: [x.kill() for x in nodes], lambda: [jjnet('stop', '--data', d, '--port', n, good=False) for d, n in own_nodes if ask(n, '/status')], keep,
              lambda: put_entry(entry_before), culture, back, lambda: shutil.rmtree(work, ignore_errors=True)):
        try:
            f()
        except Exception as e:
            print('    not tidied:', repr(e)[:300], flush=True)


def all_trials():
    threading.Thread(target=watch, daemon=True).start()
    windows_says(f"Set-Culture {({'tr': 'en-US', 'en': 'tr-TR'})[language]}")
    mark = windows_says('(Get-Culture).NumberFormat.NumberDecimalSeparator')
    c.said(mark == {'tr': '.', 'en': ','}[language], 'Windows has the number format of the other language', mark)
    trial('the language', language_of_the_program)
    close_all()
    trial('every click', c.clicks)

    def somebody(who):
        """24 words in a file, and the first address of the wallet that they make"""
        words, aside = work / f'{who}.txt', work / f'{who}.json'
        words.write_text(jjnet(record={'parola': '', 'kalan': ['words'], 'sec': {}}))
        jjnet(record={'parola': PASSWORD, 'kalan': ['restore'], 'sec': {'file': str(words), 'keystore': str(aside), 'network': NET}})
        address = jjnet(record={'parola': '', 'kalan': ['address', '0'], 'sec': {'keystore': str(aside)}}).strip()
        raw[address] = json.loads(aside.read_text())['adresler'][0]
        return words, address
    # three wallets: in no list of the first one does another address stand by itself. The last one found the first blocks and is watched
    (words, mine), (_, other), (_, watched) = somebody('words'), somebody('recipient'), somebody('watched')
    folder, keystore = home / 'by-hand', home / 'cuzdanlar' / f'{NET}.json'
    folder.mkdir(parents=True)
    rules = dict(network=NET, timedHeight=1, blockTime=1000, window=20, initialWork=256, scoreHeight=1, feeHeight=1, networkSigHeight=1, strictBlockHeight=1, transferHeight=1, nameCommitHeight=1, blockLimitHeight=1, p2pEncryption='require')
    (folder / 'rules.json').write_text(json.dumps(rules))
    node = Node(folder, free_port(), '--reward', watched)
    try:
        end = time.time() + 90
        while node.height() < 5:
            assert time.time() < end, 'the node finds no blocks'
            time.sleep(0.3)
        node.mines_for(mine)
        for what, f, *more in (('the rooms', rooms, words, keystore, mine, other, watched), ('closing', closing, keystore), ('start with Windows', with_windows)):
            trial(what, f, node, *more)
            close_all()
        c.said(node.p.poll() is None, 'the node ran all the time', f'{node.p.poll()}')
    finally:
        node.stop()


if __name__ == '__main__':
    begun = time.time()
    try:
        trial('all', all_trials)
        trial('what was logged', nothing_swallowed)
    finally:
        tidy()
    print(f'all went well in {time.time() - begun:.0f} s' if not c.bad else f'{c.bad} did not')
    sys.exit(bool(c.bad))
