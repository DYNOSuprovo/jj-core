"""python -X utf8 texts.py: does every text for the screen have its English in english.h? Run before a build; ends with 1 if something is missing.

Looked at: texts with Turkish letters stand in D(...) or in one of the tables; every D text and every table text has an entry; places like %d and {1}
are the same on both sides; the mark "HATA: " is kept; no entry is unused. Texts of the check build only (JJ_DENETIM, trial.h) are left out.
"""
import pathlib
import re
import sys

here = pathlib.Path(__file__).parent
bad = []
TURKISH = re.compile('[çğıöşüÇĞİÖŞÜ]')

entries = {}
for wide, tr, en in re.findall(r'\{ (L?)"((?:[^"\\]|\\.)*)", L?"((?:[^"\\]|\\.)*)" \}', (here / 'english.h').read_text(encoding='utf-8')):
    if (wide, tr) in entries:
        bad.append(f'twice: {tr}')
    entries[wide, tr] = en

# the language's own name; file filters written in both languages
FREE = {'Türkçe', r'Metin dosyası\0*.txt\0Her dosya\0*.*\0', r'Text file\0*.txt\0All files\0*.*\0'}


def places(x):
    return re.findall(r'%[-.0-9]*(?:ll|l|h)?[a-zA-Z]', x), sorted(re.findall(r'\{k?\d\}', x))


for (wide, tr), en in entries.items():
    if places(tr) != places(en):
        bad.append(f'places differ: {tr} | {en}')
    if tr.startswith('HATA: ') != en.startswith('HATA: '):
        bad.append(f'mark HATA: {tr}')
    if TURKISH.search(en):
        bad.append(f'Turkish letter in the English: {en}')

TABLES = ('OZELLIK_TR[4]', 'RET_KODU[]', 'HATA_CUMLE[]', 'SONUC_CUMLE[]', 'TAKAS_DURUM[]')
found, used = set(), set()
files = re.findall(r'#include "(\w+\.h)"', (here / 'jj.cpp').read_text(encoding='utf-8')) + ['jj.cpp']
TOKEN = re.compile(r'''//[^\n]*|/\*.*?\*/|"(?:[^"\\\n]|\\.)*"|(?<!\d)'(?:[^'\\\n]|\\.)+'|#include[^\n]*''', re.S)
for name in files:
    t = (here / name).read_text(encoding='utf-8')
    trial = [(0, len(t))] if name in ('trial.h', 'self_test.h') else [(m.start(), t.index('\n#endif', m.start())) for m in re.finditer(r'(?m)^#ifdef JJ_DENETIM', t)]
    tables = []
    for x in TABLES:
        m = re.search(r'static const \w+ ' + re.escape(x) + r' = \{', t)
        if m:
            found.add(x)
            tables.append((m.start(), t.index('};', m.start())))
    for m in TOKEN.finditer(t):
        if m[0][0] != '"':
            continue
        x = m[0][1:-1]
        wide = 'L' if re.search(r'(?<!\w)L$', t[:m.start()][-2:]) else ''
        start = m.start() - len(wide)
        used.add((wide, x))
        before = t[max(0, start - 300):start]
        if any(a <= start < b for a, b in trial) or 'gunluk(' in before.split(';')[-1]:
            continue
        table = any(a < start < b for a, b in tables)
        wrapped = re.search(r'(?<!\w)(D|kayit)\($', before.rstrip())
        turkish = TURKISH.search(x)
        line = f'{name}:{t.count(chr(10), 0, start) + 1}'
        if (wrapped or (table and (turkish or wide))) and x and (wide, x) not in entries:
            bad.append(f'{line}: no English: {x}')
        if turkish and not wrapped and not table and x not in FREE and name != 'english.h':
            bad.append(f'{line}: not in D(): {x}')

# foreign text: one way from bytes to wide letters (`ham` in wallet.h), and it gives a type that nothing draws (below); no format that reads bytes; one way into a menu
for name in files:
    if name in ('trial.h', 'self_test.h'):
        continue
    t = re.sub(r'//[^\n]*', '', (here / name).read_text(encoding='utf-8'))
    for what, allowed in ((r'MultiByteToWideChar\(', 'wallet.h'), (r'\bAppendMenuW\(', 'draw.h'), (r'L"[^"\n]*%[-.0-9]*(?:hs|S)', ''), (r'\bmbstowcs|\b_bstr_t|\bCA2W', ''),
                          (r'std::wstring\s*\w*[({]\s*(\w+)\.begin\(\)', '')):
        n = len(re.findall(what, t))
        if n > (2 if what.startswith('Multi') else 1) * (name == allowed):
            bad.append(f'{name}: {what} is used outside its one place')
# `Ham` has three ways out (node.h), and the compiler sees to it that there is no other. The third, `yolu`, gives the letters as they came: these are its places
PLACES = [r'(?:agIstek\(|kapiIstek\(o\.yer\.kapi, )L"GET", (?:L"/[a-z-]+/" \+ )?yolu\(ham\([\w +]+\)\), ""\)', r'yerelKlasor\(yolu\(ham\(klasor\)\)\)', r'\b(?:yol|k|cikti) = yolu\(a\.klasor\) \+ L"\\\\[a-z-]+\.txt"',
          r'birakilan = yolu\(x\.klasor\);', r'const std::wstring y = yolu\(ham\(jsonCoz\(x\)\)\); yerelKlasor\(y\)', r'L"\\\\cuzdanlar\\\\" \+ yolu\(ham\(y\.ag\)\)',
          r'return k \+ yolu\(ham\(ad\)\);', r'L"node", L"--data", yolu\(a\.klasor\)\}', r'klasor(?:Kimin|Izni)\(yolu\([ab]\.klasor\)(?:, &acilmaz)?\)', r'agAyarYaz\(L"baslattigim", yolu\(a\.klasor\)\)']
# A command line comes from `Komut` (program.h), which quotes each argument; nothing else puts one together, and nothing else starts a program
START = {'wallet.h': [r'CreateProcessW\(nullptr, &komut\[0\]'], 'room.h': [r'CreateProcessW\(nullptr, &k\[0\]'], 'window.h': [r'ShellExecuteW\(nullptr, L"open", \(sistemKlasoru\(\) \+ L"\\\\notepad\.exe"\)\.c_str\(\), Komut\('], 'jobs.h': [r'ShellExecuteW\(nullptr, L"open", url\.c_str\(\), nullptr,']}
for name in files:
    if name in ('trial.h', 'self_test.h'):
        continue
    t = re.sub(r'(?m)//[^\n"]*$', '', (here / name).read_text(encoding='utf-8'))
    n = len(re.findall(r'\b(?:CreateProcess\w*|ShellExecute\w*|WinExec|_?w?system|_w?(?:exec|spawn)\w+|_?w?popen)\s*\(', t))
    if n != sum(len(re.findall(p, t)) for p in START.get(name, [])):
        bad.append(f'{name}: a program is started at a place that is not in START')
    for m in re.finditer(r'L"(?:[^"\\\n]|\\.)*?(?:\\"| --)(?:[^"\\\n]|\\.)*"', re.sub(r'(?s)#ifdef JJ_DENETIM\n.*?#(?:endif|else)', '', t)):
        if name != 'english.h' and not re.search(r'D\($|find_first_of\($', t[:t.find(m[0])]):
            bad.append(f'{name}: a command line glued together? {m[0]}')
# A password, or a record with one in it, is wiped on every way out: `Silen` stands in the next line
SECRET = re.compile(r'std::string (\w+) = (?:[^;]*alanOku\((?:ozParola|kapiParola|takasA\[[02]\]|kS\[i\])\)|cuzdanGirdi\(|yeniKelimeler\(|dar\(a\))[^;]*;([^;]*;)')
for name in files:
    if name in ('trial.h', 'self_test.h'):
        continue
    t = re.sub(r'(?m)//[^\n"]*$', '', (here / name).read_text(encoding='utf-8'))
    # its name alone counts too, with or without a bracket: a pointer to it or a second name for it would be a way around this list
    n, known = len(re.findall(r'\byolu\b', re.sub(r'"(?:[^"\\\n]|\\.)*"', '""', t))) - 2 * (name == 'node.h'), sum(len(re.findall(p, t)) for p in PLACES)
    if n != known:
        bad.append(f'{name}: {n - known} times yolu() at a place that is not in PLACES')
    if '##' in t:
        bad.append(f'{name}: ## can put together a name that is not found here')
    if name == 'node.h' and (len(re.findall(r'\n  friend ', t)) != 4 or not re.search(r'class Ham \{\n  std::wstring y;', t)):
        bad.append('node.h: Ham has another way out')
    for m in SECRET.finditer(t):
        if not re.search(r'Silen [^;]*\b' + m[1] + r'\)', m[2]):
            bad.append(f'{name}:{t.count(chr(10), 0, m.start()) + 1}: {m[1]} is not wiped on every way out')

# ---- rooms: what belongs to one room is not shown in the next
body = lambda name, f: re.search(r'(?ms)^static [^\n]*\b' + f + r'\([^\n]*\{\n(.*?)^\}', (here / name).read_text(encoding='utf-8'))[1]
for f in ('kazmaBas', 'kazmaAyar'):
    t = body('jobs.h', f)
    if not 0 <= t.find('= odaNo;') < t.find('kapiAnahtari('):
        bad.append(f'jobs.h: {f}: the number of the room is taken after a wait')
if 'isimSuruyor.exchange(true)) {\n      if (no == odaNo) odaDurum(isimSuruyorSozu());' not in (here / 'jobs.h').read_text(encoding='utf-8'):
    bad.append('jobs.h: a name that is being bought already: said in whatever room is open')
if not re.search(r'if \([^\n]*\boda != odaNo\b', body('room.h', 'odaListeKur')):
    bad.append('room.h: odaListeKur: does not look whether the room is still the same')
if sum(len(re.findall(r'odaSatirlar\.clear\(\)', (here / x).read_text(encoding='utf-8'))) for x in files) != 1:
    bad.append('odaSatirlar is emptied outside of odaListeSil: the places on the screen would point into nothing')

# ---- windows that ask for a yes
# What is agreed to is the approved place (`KasaYeri`, wallet.h) and the terms that were read for it. So these functions, and every function they reach, may read only the
# variables at file scope that are listed here, besides plain constants; one that is not listed is refused, whoever adds it and whatever it is called
CONSENT = {
    'wallet.h': 'agYazi',
    'jobs.h': 'onayAl kazmaSarti kazmaBas kimeBagla parolaYeriYazi parolaYazildi parolaYerDegisti ozCalistir sayfaYayinla',
    'gateway.h': 'kapiYap kapiIsi',
    'confirm.h': 'kapiCizim kapiYerYazi kapiPenceresiAc kapiIslem onayHazirla onayGecerli onayCizim onayPenceresi onaySor onayIslem ucretCizim ucretPenceresi ucretIslem ucretSor',
    'wallet_window.h': 'kasaCizim kasaAdim kasaKurBas kasaIslem',
    'swaps.h': 'takasCizim takasKur takasSartAc takasMasaAc takasIlanIsi takasAnaDugme takasGeldi takasKomut takasIslem',
    'network_window.h': 'klasorOzeti klasorIzni agSecMenusu sorCizim sorIslem sorBak sorPenceresi sorSor sorKaydir sorKutu sorSonda sorTus sorAcik sorVar',
    'room.h': 'kendiSor',
    'tray.h': 'kapanCizim kapanIslem kapanPenceresi',
}
ALLOW = {
    'parolaYer kazmaYer kasaHedef takasYerim': 'the approved places',
    'kazmaAdres kimeBag onayBu kY kapiAcik kapiSiradaki takasSart takasSecili': 'what is agreed to: address, recipient, terms, request, offer',
    'ucretMiktar ucretNe kapanAd kapanKapi kapanKlasor kapanDurum': 'the same for the fee and for the node that is stopped when the picture closes',
    'takasIlan takasAcik takasBenim takasBenAdres takasSoru': 'the lists of the swap desk: read for takasYerim and cleared with it (takasYereGec, takasKapat)',
    'takasYerNo takasNesil takasNo takasHazir takasIlanVar takasIlanOkunuyor takasPostasi takasPostaKilit takasAcikMasa takasSayi': 'to which place, desk or question an answer belongs',
    'takasG takasPan takasPencere takasA takasYaz takasBekler takasBas takasDevam takasYer takasSatar takasParaNo takasSartIlk takasRed takasCikis': 'the window of the desk: view, fields, buttons',
    'takasSoz takasParolaSoz takasSorun takasSonDurum takasEk': 'its sentences',
    'onayPan onayPencere onayAlan onayYap onayCevap onayAcildi ucretPan ucretPencere ucretKabul ucretCevap kapanPan kapanPencere': 'the other windows, likewise',
    'kapiPan kapiPencere kapiMetin kapiParola kapiIzin kapiKilit kapiBekliyor kapiCalisiyor kapiSoylendi kapiYanitKilit kapiYanitli kazmaEvet parolaDolu': 'likewise',
    'kasaPan kasaPencere kasaAdimi kasaSonuc kasaKelime sinaNo kS kSec kVazgec kDosya kP1 kP2 kKur kGoster': 'likewise',
    'ozPencere ozParola ozAlan ozRenk odaNo OZELLIK odaSekme odaDurumYazi odaIste odaIsteNo panelAlanEski tepsiUzerinde': 'likewise',
    'odaBekci masaBekci kapiBekci kasaBekci': 'whether the user has left the computer: a password field is then emptied, nothing else',
    'odaSonucSoz odaIsimListe odaYine isimBiten': 'what stands below the button and which name the list is read again for: shown afterwards, never signed',
    'isimSuruyor isimKilit isimSonuc isimKod isimAdi paraYolda kapanIs kapanDevir kapanGec kapanAg kapanEvet': 'the name that is being bought, the money on its way, and the question before that is cut off',
    'sorPan sorPencere sorEvet sorCevap sorOkundu sorBaslik sorEvetYazi sorYuk sorTam sorKay sorTeker sorYazi sorSonra': 'the window of the question about a folder: its text is given to it',
    'ucretKapali onayKapali sorKapali': 'the room that a question has switched off, to be switched on when it ends',
    'ana ornek calisiyor ingilizce denetim denemeKay denemeEvet denemeSure denemeDpi': 'the program: its main window, its language, and the switches of the check build',
}
ALLOW = set(' '.join(ALLOW).split())
# one function, one variable: read for something that is no part of what is agreed to
ONLY = {
    ('kazmaBas', 'agVar'): 'without a node nothing begins', ('kazmaBas', 'agMaden'): 'whether the button means start or stop', ('kazmaBas', 'agKapi'): 'where mining is stopped: nothing is agreed to for that',
    ('kazmaNotu', 'agVar'): 'the note beside the button', ('kazmaNotu', 'agMaden'): 'the note beside the button',
    ('baskaKazan', 'agListe'): 'can only refuse', ('baskaKazan', 'agListeKilit'): 'can only refuse', ('baskaKazan', 'agKapi'): 'can only refuse',
    ('bilinenAglar', 'agListe'): 'the one read for the menu and for the warning about a borrowed name', ('bilinenAglar', 'agListeKilit'): 'the same',
    ('kapiAnahtari', 'agListe'): 'the key file of the node at the port that is given', ('kapiAnahtari', 'agListeKilit'): 'the same', ('kapiAnahtari', 'kapiAnahtarYolu'): 'the check build',
    ('ozCalistir', 'agKapi'): 'the address of a page that is opened in the browser', ('agSecMenusu', 'agKapi'): 'the tick in the menu', ('klasorEkle', 'agKlasor'): 'the check build', ('bilgi', 'agKlasor'): 'the check build',
    ('kaziyorNotu', 'agBekler'): 'the note beside the button', ('kaziyorNotu', 'agHiz'): 'the note beside the button', ('cuzdanYap', 'ciktiGizli'): 'keeps secrets out of the log',
    ('odaOnde', 'sahne'): 'which window owns the new one', ('odaOnde', 'odaHazir'): 'the same', ('odaOnde', 'denemeArkada'): 'the check build',
    ('panelOlcek', 'yuk'): 'a parameter of its own has this name', ('panelAc', 'yuk'): 'the same', ('radyal', 'PW'): 'the size of the picture', ('radyal', 'PH'): 'the size of the picture',
    ('kendiSor', 'beklenen'): 'the question waits until no job is waited for', ('kendiSor', 'ilkKlasor'): 'what is written into the settings after the yes; the question is about the folder of kendiBul, which is this one', ('kendiSor', 'ilkKapi'): 'the same',
    ('kurulumAc', 'tekKopya'): 'lets the next picture open', ('ayarYolu', 'agKlasor'): 'the check build',
    ('takasOkut', 'agVar'): 'reads again only while a node answers',
}
# a variable that a function keeps from one call to the next: what was read for one place could be shown for another
KEPT = {
    ('kendiSor', 'soruluyor'): 'the question stands on the screen already', ('takasPostaNo', 'no'): 'counts the messages', ('istisna', 'n'): 'counts what is written to the log', ('kapiIstekIs', 'yazildi'): 'what is written to the log once',
    ('kapiListe', 'once'): 'what is written to the log once', ('kaziyorNotu', 'y'): 'room for the sentence it gives back, written anew at each call',
}
# the present place is taken over whole into the variable that the window then shows, and only here; everywhere else it is only compared with
CAPTURE = {
    'parolaYeriYazi': 'while the password field is empty', 'parolaYazildi': 'at the first letter of the password', 'parolaYerDegisti': 'the press is refused then', 'kazmaBas': 'the first press: the sentence with the place follows',
    'ozCalistir': 'work without a password', 'takasYereGec': 'all that was shown or typed for the old place goes', 'kapiYap': 'a request is read: the window follows', 'takasAc': 'the desk opens: its window is drawn with it',
}
# not looked into: what they do is no sentence that somebody agrees to
PASS = {
    'kayit': 'writes the log', 'gunluk': 'writes the log of the check build', 'takasHaber': 'a notice beside the clock', 'haberGeri': 'takes such a notice back', 'arkada': 'runs what it is given, and that is looked at where it stands. In the thread of the windows it lets their messages through until that is done, so timers and notices run in between: whoever calls it looks afterwards whether his window and his place are still the same',
    'isci': 'runs what it is given in a thread of its own, and that is looked at where it stands',
    'kutuBasla': 'what counts as read in the inbox', 'kutuOkundu': 'the same', 'kapat': 'closes the picture. It reads which node belongs to it and asks whether that one is to stop: that window (kapanPenceresi) is looked at itself', 'agGec': 'goes to another network: asks by itself (klasorIzni)', 'agListeBak': 'reads the list of networks again for the next menu', 'kasaPenceresiAc': 'opens the window of the wallet, which is looked at itself',
    'kasaBittiGoster': 'after the wallet is made: its result, and the list of the wallet room read again for the present place', 'odaYenile': 'draws the whole room again, with what the picture knows at this moment (node, mining, lists). What stands below its password is parolaYeriYazi, and that is looked at itself', 'odaYerlesim': 'places the fields',
    'odaBitti': 'after the work: its result. The list beside it is then read again for the present place, which can be another one than that of the work', 'odaKalanGoster': 'the result of work whose room was left', 'kazmaBak': 'after the work: the numbers about mining', 'jjnetKomutu': 'the path of jjnet, and in the check build another one', 'kendiBul': 'which node belongs to the picture, and whether it runs: the question that follows (klasorIzni) is about its folder and is looked at itself', 'cuzdanKaydi': 'writes the log', 'yerlestir': 'where a window opens',
    'klasorBilgisi': 'asks jjnet what the folder that is given will do. It follows the folder and keeps the answer until a file in it changes; it reads nothing about the network that is listened to',
    'hataTurkce': 'turns a sentence of the wallet program, which has ended by then, into the user\'s language. If the wallet says that no node answers it names the port of the node that is listened to now, which can be another one than the wallet asked: a hint beside a failure, never part of what is agreed to',
}


def clean(t):  # without comments, texts, letters, the check build's parts and the preprocessor's lines
    t = TOKEN.sub(lambda m: {'"': '""', "'": "' '"}.get(m[0][0], ' '), t)
    t = re.sub(r'(?m)^#ifdef JJ_DENETIM\n.*?^#(?:endif|else)[^\n]*', '', t, flags=re.S)
    t = re.sub(r'(?m)^[ \t]*#(?:[^\n]*\\\n)*[^\n]*', '', t)
    return re.sub(r'(?<=\w)\s+\(', '(', t)  # a call with a space before its bracket is a call


bodies, glob, constant, types, announced, values = {}, {}, set(), [], [], []
for name in files:
    if name in ('trial.h', 'self_test.h', 'english.h'):
        continue
    t = clean((here / name).read_text(encoding='utf-8'))
    whole = TOKEN.sub(lambda m: '""' if m[0][0] == '"' else ' ', (here / name).read_text(encoding='utf-8'))
    if re.search(r'%:|\?\?=|\\[ \t]*\n', whole) or set(x.strip() for x in re.findall(r'#\s*define\b([^\n]*)', whole)) - {'NOMINMAX', 'UNICODE', '_UNICODE', 'WIN32_LEAN_AND_MEAN'}:
        bad.append(f'{name}: a macro can hide what is read')
    # file scope, one statement after the other: a body, or up to the semicolon. Where in the line something begins does not matter
    at = depth = round_ = 0
    for i, c in enumerate(t):
        round_ += (c == '(') - (c == ')')
        if round_:
            continue
        if c == '{':
            if not depth:
                opened = i
            depth += 1
        elif c == '}':
            depth -= 1
            head = re.sub(r'\s+', ' ', t[at:opened]).strip() if not depth else ''
            while (shorter := re.sub(r'\([^()]*\)', '\x01', head)) != head:
                head = shorter
            if not depth and (m := re.search(r'([\w~]+|operator\W+)\x01(?: const| noexcept| override| ?-> ?[\w:<>*& ]+)*$', head)) and '=' not in head.replace(m[1], ''):
                bodies.setdefault(m[1], []).append((name, t[at + len(t[at:opened]) :i]))
                at = i + 1
        elif c == ';' and not depth:
            whole, at = t[at:i].strip(), i + 1
            if re.search(r'[=(,{]\s*\[[^\[\]]*\]\s*(?:\(|\{|mutable\b|noexcept\b|->)|\(\s*\*\s*\w+(?:\[\w*\])?\s*\)\s*\(|\bstd::function\b', whole) and not re.match(r'(?:typedef|(?:static )?struct)\b', whole):
                bad.append(f'{name}: a function kept in a variable: what it reads cannot be followed: {whole[:60]}')
                continue
            line = whole
            while (shorter := re.sub(r'<[^<>;{}]*>', '', re.sub(r'\{[^{}]*\}', '\0', line))) != line:
                line = shorter
            line = re.sub(r'\s+', ' ', line)
            if re.match(r'(?:template )?(?:static const |static )?(?:struct|class|union|enum)\b[^=]*\0', line):
                types.append((name, whole))
                line = re.sub(r'(?:struct|class|union|enum)\b[^\0]*\0', 'x', line)
                if re.fullmatch(r'(?:template )?x', line):
                    continue
            if not line or re.match(r'(?:using|typedef|friend|static_assert|(?:struct|class|enum) \w+$|template (?:struct|class) \w+$)', line):
                continue
            while (shorter := re.sub(r'\([^()]*\)|\[[^\[\]]*\]', '\x01', line)) != line:
                line = shorter
            if '=' not in line and re.match(r'(?:static |inline |extern "" )*[\w:*&\x00 ]+[ *&]\w+\x01(?: noexcept)?$', line) and re.search(r'\w\(', whole):
                announced.append((name, line))  # a function that is only announced, or a variable with its value in round brackets
                continue
            for part in line.split(','):
                m = re.search(r'(\w+)[ \x01]*$', part.split('=')[0].split('\0')[0])
                if not m:
                    bad.append(f'{name}: not understood at file scope: {whole[:80]}')
                    continue
                glob[m[1]] = name
                if re.match(r'(?:static )?(?:const|constexpr)\b', line) and '*' not in line:
                    constant.add(m[1])
                    values.append((name, m[1], whole))


for name, line in announced:  # announced and nowhere written: a variable then
    if (m := re.search(r'(\w+)\x01', line)) and m[1] not in bodies:
        glob[m[1]] = name


def reads(b):  # the variables at file scope and the functions named in it, with or without a call: a function can be handed on
    b = re.sub(r'\bsimdikiKasa\(\) == \w+(?:\.\w+)*', '', b)
    b = re.sub(r'\b(?:std|Gdiplus)::\w+', '', b)
    w = set(re.findall(r'(?<![\w.])(?<!->)(\w+)', b))
    called = set(re.findall(r'(?<![\w.])(?<!->)(\w+)\(', b)) | set(re.findall(r'(?<=[(,&={<])\s*(\w+)\s*(?=[),;}>])', b))
    return (w & set(glob)) - constant, called & set(bodies)


came, todo = {}, []
for name, t in types:  # a member function stands in its type and is called without its type's name: it reads no variable at all, and what it calls is followed like the rest
    own = set(re.findall(r'(?m)^ *(?:const )?[\w:<>* ]+? ((?:\w+(?: = [^,;]+)?, )*\w+(?: = [^,;]+)?);', t))  # fields that have the name of a variable
    own = set(re.findall(r'\w+', ' '.join(own)))
    for x in sorted(reads(t)[0] - ALLOW - own):
        bad.append(f'{name}: {re.sub(r"[{].*", "", t, flags=re.S).strip()} reads {x}')
    for x in sorted(reads(t)[1] - own - set(PASS) - set(re.findall(r'(\w+)\([^()]*\)(?: const| noexcept)* *\{', t))):
        came[x] = None
        todo.append(x)
for name, x, t in values:  # a constant with a function in it
    if held := sorted(set(re.findall(r'\w+', t)) & set(bodies) - {'D'}):
        bad.append(f'{name}: {x} holds {held[0]}: what it reads cannot be followed')
for name, functions in CONSENT.items():
    for f in functions.split():
        if not any(n == name for n, _ in bodies.get(f, [])):
            bad.append(f'{name}: {f} is not found, so what it shows is not looked at')
        came[f] = None
        todo.append(f)
used_only, used_allow, used_kept = set(), set(), set()
while todo:
    f = todo.pop()
    for name, b in bodies.get(f, []):
        if f in CAPTURE:
            b = re.sub(r'\b(?:const KasaYeri )?(?:yer|parolaYer|kazmaYer|takasYerim) = (?:[\w.\[\]]+ \? parolaYer : )?simdikiKasa\(\);', '', b)
        variables, functions = reads(b)
        way, g = f, came[f]
        while g:
            way, g = way + ' < ' + g, came[g]
        for x in re.findall(r'\bstatic\s+(?!const\b|constexpr\b)[^;={(]*?(\w+)\s*(?:\[\w*\])?\s*[;={(]', b):
            used_kept.add((f, x))
            if (f, x) not in KEPT:
                bad.append(f'{name}: {way}: keeps {x} from one call to the next')
        for x in sorted(variables):
            used_only.add((f, x))
            used_allow.add(x)
            if x not in ALLOW and (f, x) not in ONLY:
                bad.append(f'{name}: {way}: asks for a yes and reads {x} ({glob[x]}), which is not on the list')
        for c in sorted(functions):
            if c == 'simdikiKasa':
                bad.append(f'{name}: {way}: asks for a yes and reads the present place anew')
            elif c not in came and c not in PASS:
                came[c] = f
                todo.append(c)
bad += [f'on the list of variables, but not read: {x}' for x in sorted(ALLOW - used_allow)] + [f'on the list, but not read: {x}' for x in sorted(set(ONLY) - used_only)]
bad += [f'on the list of what is kept, but not there: {x}' for x in sorted(set(KEPT) - used_kept)]
bad += [f'{x} is passed over, but is no function' for x in sorted(set(PASS) | set(CAPTURE)) if x not in bodies]
bad += [f'table not found: {x}' for x in TABLES if x not in found]
bad += [f'not used any more: {tr}' for wide, tr in entries if (wide, tr) not in used]
print(f'{len(entries)} texts:', 'all fine' if not bad else '')
print('\n'.join(bad))
sys.exit(bool(bad))
