// ---------------------------------------------------------------- data from outside: work in threads, JSON, requests to the node
// Everything the picture reads from the node, from files and from the wallet program goes through here. The node can be somebody else's or taken over: its answers are data that may be false.
static void kayit(const char* bicim, ...);
// An exception (memory, a text cut in the wrong place) must not end the program while a payment runs: it is logged, the window stays.
static void istisna(const char* yer, const char* ne) {
  static std::atomic<int> n{0};
  if (n++ < 200) kayit("beklenmeyen hata: %s: %s", yer, ne);
}
template <WNDPROC F> static LRESULT CALLBACK korunan(HWND h, UINT m, WPARAM w, LPARAM l) { // every window procedure runs inside this
  try {
    return F(h, m, w, l);
  } catch (const std::exception& e) {
    istisna("pencere", e.what());
  } catch (...) { istisna("pencere", "?"); }
  return DefWindowProcW(h, m, w, l);
}
static bool korumali(const char* yer, const std::function<void()>& f) {
  try {
    f();
    return true;
  } catch (const std::exception& e) {
    istisna(yer, e.what());
  } catch (...) { istisna(yer, "?"); }
  return false;
}
static void isci(const char* yer, std::function<void()> f) { // one piece of work in a thread
  std::thread([yer, f] { korumali(yer, f); }).detach();
}
static std::atomic<bool> calisiyor{true}; // false: the program is closing
static void surekli(const char* yer, void (*f)()) { // a loop that goes on until the program ends; begins again after an exception
  std::thread([yer, f] {
    while (calisiyor && !korumali(yer, f)) Sleep(3000);
  }).detach();
}
// the folder of Windows itself; programs of Windows are started by their full path, so that a file of the same name next to ours is not
static std::wstring sistemKlasoru() {
  wchar_t y[MAX_PATH] = L"";
  const UINT n = GetSystemDirectoryW(y, MAX_PATH);
  return n && n < MAX_PATH ? y : L"C:\\Windows\\System32";
}
static DWORD anaIs = 0; // the thread of the windows
static bool kapanisIletisi(MSG& m); // for the window that asks before closing: true: done, false: not for it
// while the wallet works the window does not freeze: drawing and timers go on. Keyboard and mouse are not taken meanwhile (no second job on top of half a one).
static bool beklerkenCiz() {
  MSG m;
  while (PeekMessageW(&m, nullptr, 0, 0, PM_REMOVE)) {
    if (m.message == WM_QUIT) {
      PostQuitMessage((int)m.wParam);
      return false;
    }
    if (kapanisIletisi(m)) continue; // it can stand there while a job is waited for, and has to be answered
    if ((m.message >= WM_KEYFIRST && m.message <= WM_KEYLAST) || (m.message >= WM_MOUSEFIRST && m.message <= WM_MOUSELAST) ||
        (m.message >= WM_NCMOUSEMOVE && m.message <= WM_NCXBUTTONDBLCLK))
      continue;
    TranslateMessage(&m);
    DispatchMessageW(&m);
  }
  return true;
}
// The end of the program, from wherever the window thread learns of it. Nothing is waited for: a job in another thread may need this thread for its own end.
// A wallet program that has its record goes on by itself; what must not be cut off is asked about before (takasDurdurur, isDurdurur).
static void cik() {
  calisiyor = false;
  kayit("kapandi");
  ExitProcess(0);
}
static int beklenen = 0; // how many pieces of work the thread of the windows waits for; only this thread changes it
// a key or anything else for a window p with fields and buttons; true: done. Enter on a button presses that button: ours are drawn by us, so Windows does not count them
// as buttons that Enter can press and would press the one of DM_GETDEFID, which is the yes. A key held down since the window before presses nothing.
static bool pencereIletisi(HWND p, MSG& m) {
  if (!p) return false;
  if (m.message == WM_KEYDOWN && m.wParam == VK_RETURN && m.hwnd != p && IsChild(p, m.hwnd)) {
    wchar_t sinif[16] = L"";
    GetClassNameW(m.hwnd, sinif, 16);
    if (!_wcsicmp(sinif, L"Button")) {
      if (!(m.lParam & (1 << 30)) && IsWindowEnabled(m.hwnd))
        SendMessageW(GetParent(m.hwnd), WM_COMMAND, MAKEWPARAM(GetDlgCtrlID(m.hwnd), BN_CLICKED), (LPARAM)m.hwnd);
      return true;
    }
  }
  return IsDialogMessageW(p, &m) != 0;
}
// does the work in a thread of its own; if called from the thread of the windows, drawing goes on until it is done
#ifdef JJ_DENETIM
static std::function<void()> denemeBeklerken; // check build: happens once, on the thread of the windows, while the next piece of work is waited for, however fast that work is
#endif
static void arkada(const std::function<void()>& is) {
  if (GetCurrentThreadId() != anaIs) {
    is();
    return;
  }
  std::exception_ptr hata;
  std::thread t([&] {
    try {
      is();
    } catch (...) { hata = std::current_exception(); }
  });
  HANDLE h = (HANDLE)t.native_handle();
  beklenen++;
#ifdef JJ_DENETIM
  if (denemeBeklerken) std::exchange(denemeBeklerken, nullptr)();
#endif
  while (WaitForSingleObject(h, 0) == WAIT_TIMEOUT) {
    if (!beklerkenCiz()) cik();
    MsgWaitForMultipleObjects(1, &h, FALSE, 15, QS_ALLINPUT);
  }
  t.join();
  beklenen--;
  if (hata) std::rethrow_exception(hata);
}
// ---- small JSON reader. jsonDogru is asked first, for every text from outside; the others then find their way in it.
// The whole text has to be one correct JSON value. In an object no key may stand twice and no key may be written with an escape: of two equal keys this reader would take the first and
// another program the last, and what is shown here would not be what is done there.
static bool jsonDeger(const std::string& s, size_t& i, int derin);
static bool jsonYazi(const std::string& s, size_t& i, bool anahtar) { // s[i] == '"'
  auto on6 = [&](size_t j) -> int {
    if (j + 4 > s.size()) return -1;
    int v = 0;
    for (size_t k = j; k < j + 4; k++) {
      const char c = s[k];
      const int d = c >= '0' && c <= '9' ? c - '0' : c >= 'a' && c <= 'f' ? c - 'a' + 10 : c >= 'A' && c <= 'F' ? c - 'A' + 10 : -1;
      if (d < 0) return -1;
      v = v * 16 + d;
    }
    return v;
  };
  for (i++; i < s.size();) {
    const unsigned char c = s[i];
    if (c == '"') {
      i++;
      return true;
    }
    if (c < 0x20) return false;
    if (c == '\\') {
      if (anahtar || i + 1 >= s.size()) return false;
      const char k = s[i + 1];
      if (k != 'u') {
        if (!strchr("\"\\/bfnrt", k) || !k) return false;
        i += 2;
        continue;
      }
      const int a = on6(i + 2);
      if (a < 0 || (a >= 0xDC00 && a < 0xE000)) return false;
      i += 6;
      if (a >= 0xD800 && a < 0xDC00) { // half of a pair: the other half has to follow
        if (i + 1 >= s.size() || s[i] != '\\' || s[i + 1] != 'u') return false;
        const int b = on6(i + 2);
        if (b < 0xDC00 || b >= 0xE000) return false;
        i += 6;
      }
      continue;
    }
    if (c < 0x80) {
      i++;
      continue;
    }
    const int n = c >= 0xC2 && c < 0xE0 ? 1 : c >= 0xE0 && c < 0xF0 ? 2 : c >= 0xF0 && c < 0xF5 ? 3 : 0; // UTF-8: only the shortest form, no halves
    if (!n || i + n >= s.size()) return false;
    for (int k = 1; k <= n; k++)
      if (((unsigned char)s[i + k] & 0xC0) != 0x80) return false;
    const unsigned char d = s[i + 1];
    if ((c == 0xE0 && d < 0xA0) || (c == 0xED && d >= 0xA0) || (c == 0xF0 && d < 0x90) || (c == 0xF4 && d >= 0x90)) return false;
    i += n + 1;
  }
  return false;
}
static void jsonBosluk(const std::string& s, size_t& i) {
  while (i < s.size() && (s[i] == ' ' || s[i] == '\n' || s[i] == '\r' || s[i] == '\t')) i++;
}
static bool jsonDeger(const std::string& s, size_t& i, int derin) {
  jsonBosluk(s, i);
  if (i >= s.size() || derin > 64) return false;
  const char c = s[i];
  if (c == '"') return jsonYazi(s, i, false);
  if (c == '{' || c == '[') {
    const char son = c == '{' ? '}' : ']';
    std::vector<std::string_view> adlar;
    i++;
    jsonBosluk(s, i);
    if (i < s.size() && s[i] == son) {
      i++;
      return true;
    }
    for (;;) {
      if (c == '{') {
        jsonBosluk(s, i);
        const size_t a = i;
        if (i >= s.size() || s[i] != '"' || !jsonYazi(s, i, true)) return false;
        adlar.push_back(std::string_view(s).substr(a, i - a));
        jsonBosluk(s, i);
        if (i >= s.size() || s[i++] != ':') return false;
      }
      if (!jsonDeger(s, i, derin + 1)) return false;
      jsonBosluk(s, i);
      if (i >= s.size()) return false;
      if (s[i] == ',') {
        i++;
        continue;
      }
      if (s[i++] != son) return false;
      std::sort(adlar.begin(), adlar.end());
      return std::adjacent_find(adlar.begin(), adlar.end()) == adlar.end();
    }
  }
  for (const char* k : {"true", "false", "null"})
    if (!s.compare(i, strlen(k), k)) {
      i += strlen(k);
      return true;
    }
  auto rakamlar = [&] {
    const size_t a = i;
    while (i < s.size() && isdigit((unsigned char)s[i])) i++;
    return i > a;
  };
  if (c == '-') i++;
  if (i < s.size() && s[i] == '0') i++;
  else if (!rakamlar()) return false;
  if (i < s.size() && s[i] == '.') {
    i++;
    if (!rakamlar()) return false;
  }
  if (i < s.size() && (s[i] == 'e' || s[i] == 'E')) {
    i++;
    if (i < s.size() && (s[i] == '+' || s[i] == '-')) i++;
    if (!rakamlar()) return false;
  }
  return true;
}
static bool jsonDogru(const std::string& s) {
  size_t i = 0;
  if (!jsonDeger(s, i, 0)) return false;
  jsonBosluk(s, i);
  return i == s.size();
}
// jsonAtla: s[i] is the start of a value; gives the place where the value ends
static size_t jsonAtla(const std::string& s, size_t i) {
  while (i < s.size() && isspace((unsigned char)s[i])) i++;
  if (i >= s.size()) return i;
  if (s[i] == '"') {
    for (i++; i < s.size() && s[i] != '"'; i++)
      if (s[i] == '\\') i++;
    return i < s.size() ? i + 1 : i;
  }
  if (s[i] == '{' || s[i] == '[') {
    int d = 0;
    for (; i < s.size(); i++) {
      if (s[i] == '"') i = jsonAtla(s, i) - 1;
      else if (s[i] == '{' || s[i] == '[') d++;
      else if ((s[i] == '}' || s[i] == ']') && --d == 0) return i + 1;
    }
    return i;
  }
  while (i < s.size() && s[i] != ',' && s[i] != '}' && s[i] != ']') i++;
  return i;
}
// gives the value of a top-level field of the object (s[bas] == '{') RAW (a string with its quotes); empty if there is none
static std::string jsonAlan(const std::string& s, size_t bas, const char* anahtar) {
  size_t i = bas + 1;
  while (i < s.size()) {
    while (i < s.size() && (isspace((unsigned char)s[i]) || s[i] == ',')) i++;
    if (i >= s.size() || s[i] != '"') return "";
    size_t ks = jsonAtla(s, i);
    if (ks < i + 2) return "";
    std::string k = s.substr(i + 1, ks - i - 2);
    i = ks;
    while (i < s.size() && (isspace((unsigned char)s[i]) || s[i] == ':')) i++;
    size_t ds = jsonAtla(s, i);
    if (k == anahtar) return s.substr(i, ds - i);
    i = ds;
  }
  return "";
}
// all top-level fields of the object at once, raw
static std::map<std::string, std::string> jsonAlanlar(const std::string& s) {
  std::map<std::string, std::string> o;
  if (s.empty() || s[0] != '{') return o;
  size_t i = 1;
  while (i < s.size()) {
    while (i < s.size() && (isspace((unsigned char)s[i]) || s[i] == ',')) i++;
    if (i >= s.size() || s[i] != '"') break;
    const size_t ks = jsonAtla(s, i);
    if (ks < i + 2) break;
    const std::string k = s.substr(i + 1, ks - i - 2);
    i = ks;
    while (i < s.size() && (isspace((unsigned char)s[i]) || s[i] == ':')) i++;
    const size_t ds = jsonAtla(s, i);
    o[k] = s.substr(i, ds - i);
    i = ds;
  }
  return o;
}
// turns a raw JSON string ("...") into plain text
static std::string jsonCoz(const std::string& h) {
  std::string o;
  if (h.size() < 2 || h[0] != '"') return o;
  for (size_t i = 1; i + 1 < h.size(); i++) {
    char c = h[i];
    if (c != '\\') {
      o += c;
      continue;
    }
    c = h[++i];
    if (c == 'n') o += '\n';
    else if (c == 'r') o += '\r';
    else if (c == 't') o += '\t';
    else if (c == 'b') o += '\b';
    else if (c == 'f') o += '\f';
    else if (c == 'u' && i + 4 < h.size()) {
      unsigned k = (unsigned)strtoul(h.substr(i + 1, 4).c_str(), nullptr, 16);
      i += 4;
      if (k >= 0xD800 && k < 0xDC00 && i + 6 < h.size() && h[i + 1] == '\\' && h[i + 2] == 'u') {
        unsigned d = (unsigned)strtoul(h.substr(i + 3, 4).c_str(), nullptr, 16);
        k = 0x10000 + ((k - 0xD800) << 10) + (d - 0xDC00);
        i += 6;
      }
      if (k < 0x80) o += (char)k;
      else if (k < 0x800) {
        o += (char)(0xC0 | (k >> 6));
        o += (char)(0x80 | (k & 63));
      } else if (k < 0x10000) {
        o += (char)(0xE0 | (k >> 12));
        o += (char)(0x80 | ((k >> 6) & 63));
        o += (char)(0x80 | (k & 63));
      } else {
        o += (char)(0xF0 | (k >> 18));
        o += (char)(0x80 | ((k >> 12) & 63));
        o += (char)(0x80 | ((k >> 6) & 63));
        o += (char)(0x80 | (k & 63));
      }
    } else o += c;
  }
  return o;
}
static std::string harfRakam(const std::string& o, const char* a) {
  std::string s = jsonCoz(jsonAlan(o, 0, a));
  if (s.size() > 100) return "";
  for (char c : s)
    if (!isalnum((unsigned char)c) && c != '-') return "";
  return s;
}
static std::vector<std::string> jsonDizi(const std::string& h) {
  std::vector<std::string> o;
  if (h.empty() || h[0] != '[') return o;
  size_t i = 1;
  while (i < h.size()) {
    while (i < h.size() && (isspace((unsigned char)h[i]) || h[i] == ',')) i++;
    if (i >= h.size() || h[i] == ']') break;
    size_t j = jsonAtla(h, i);
    if (j <= i) break;
    o.push_back(h.substr(i, j - i));
    i = j;
  }
  return o;
}
static bool tamMi(const std::string& h) { // a plain whole number that fits: 1.5, 1e5 and thirty digits are none. The programs in Rust read them so too
  const size_t eksi = !h.empty() && h[0] == '-';
  if (h.size() == eksi || h.size() > 18 + eksi || (h[eksi] == '0' && h.size() > 1)) return false;
  return h.find_first_not_of("0123456789", eksi) == std::string::npos;
}
static long long jsonTam(const std::string& ham) { return tamMi(ham) ? atoll(ham.c_str()) : 0; } // a raw whole number; anything else is 0
static int jsonAdet(const std::string& ham) { return (int)std::clamp(jsonTam(ham), 0LL, 2000000000LL); } // a count: never negative, fits an int
// ---- request to the node: this computer only (127.0.0.1), and wherever the answer points to is not followed. The answer is read up to a size and a time in all, however slowly it comes.
// Empty: no answer, too much, too late, or no correct JSON. If the thread of the windows asks, the question is put by another thread and drawing goes on.
static const size_t EN_COK_CEVAP = 16u << 20;
static std::string kapiIstekIs(int kapi, const wchar_t* yontem, const std::wstring& yol, const std::string& govde, DWORD sure) {
  std::string cevap;
  if (kapi < 1 || kapi > 65535) return cevap;
  HINTERNET s = WinHttpOpen(L"JJ", WINHTTP_ACCESS_TYPE_NO_PROXY, nullptr, nullptr, 0);
  if (!s) return cevap;
  const ULONGLONG bit = GetTickCount64() + sure;
  const int bir = (int)std::min<DWORD>(sure, 4000);
  WinHttpSetTimeouts(s, std::min(bir, 2000), std::min(bir, 2000), bir, bir);
  HINTERNET c = WinHttpConnect(s, L"127.0.0.1", (INTERNET_PORT)kapi, 0),
            r = c ? WinHttpOpenRequest(c, yontem, yol.c_str(), nullptr, WINHTTP_NO_REFERER, WINHTTP_DEFAULT_ACCEPT_TYPES, 0) : nullptr;
  bool tamam = false;
  if (r) {
    DWORD kapali = WINHTTP_DISABLE_REDIRECTS | WINHTTP_DISABLE_COOKIES | WINHTTP_DISABLE_AUTHENTICATION, baslik = sure;
    if (WinHttpSetOption(r, WINHTTP_OPTION_DISABLE_FEATURE, &kapali, sizeof kapali) &&
        WinHttpSetOption(r, WINHTTP_OPTION_RECEIVE_RESPONSE_TIMEOUT, &baslik, sizeof baslik) &&
        WinHttpSendRequest(r, L"content-type: application/json\r\n", (DWORD)-1, govde.empty() ? WINHTTP_NO_REQUEST_DATA : (LPVOID)govde.data(),
                           (DWORD)govde.size(), (DWORD)govde.size(), 0) &&
        WinHttpReceiveResponse(r, nullptr)) {
      char t[16384];
      for (;;) {
        DWORD var = 0, n = 0;
        if (GetTickCount64() > bit || !WinHttpQueryDataAvailable(r, &var)) break;
        if (!var) {
          tamam = true;
          break;
        }
        if (!WinHttpReadData(r, t, std::min<DWORD>(var, sizeof t), &n) || !n || cevap.size() + n > EN_COK_CEVAP) break;
        cevap.append(t, n);
      }
    }
    WinHttpCloseHandle(r);
  }
  if (c) WinHttpCloseHandle(c);
  WinHttpCloseHandle(s);
  if (tamam && jsonDogru(cevap)) return cevap;
  static std::atomic<bool> yazildi{false};
  if (!cevap.empty() && !yazildi.exchange(true)) kayit("ag: dugumun bir cevabi okunmadi (bozuk, cok buyuk ya da cok yavas)");
  return "";
}
static std::string kapiIstek(int kapi, const wchar_t* yontem, const std::wstring& yol, const std::string& govde, DWORD sure = 10000) {
  std::string c;
  arkada([&] { c = kapiIstekIs(kapi, yontem, yol, govde, sure); });
  return c;
}
static int agKapi = 7801; // port of the node the picture listens to; 0: none
static std::string agIstek(const wchar_t* yontem, const std::wstring& yol, const std::string& govde) { return kapiIstek(agKapi, yontem, yol, govde); }
// a file that has to be JSON; empty if it is missing, too large or not correct
static std::string dosyaOku(const std::wstring& y) {
  std::string b;
  if (FILE* f = _wfopen(y.c_str(), L"rb")) {
    char t[4096];
    size_t n;
    while (b.size() < 1000000 && (n = fread(t, 1, sizeof t, f)) > 0) b.append(t, n);
    fclose(f);
  }
  return b;
}
static std::string jsonDosya(const std::wstring& y) {
  std::string b = dosyaOku(y);
  return jsonDogru(b) ? b : "";
}
