// ---------------------------------------------------------------- the wallet window
// The password is shown as dots; the number of characters typed and whether both passwords are equal is said at once.
// The 24 words are not shown: the wallet program (jjnet.exe next to this one) reads them from the chosen file. It gets the password through a pipe, never on a command line.
static HWND kasaPencere = nullptr, kDosya = nullptr, kP1 = nullptr, kP2 = nullptr, kDurum = nullptr, kKur = nullptr, kGoster = nullptr;
static std::wstring denemeKasa;
// ---- a wallet for each network: the chain without a name (the real JJ chain) has JJ\cuzdan.json, every named network JJ\cuzdanlar\<network>.json. Neither is ever opened on another network:
// the path is chosen here, and the name of the network stands in the keystore too, so the wallet program refuses it at a node of another network. If the network is unknown (the node has never answered) there is no wallet either.
static bool agAdiBu(std::string& ad, bool& isaret) {
  std::lock_guard<std::mutex> k(agKilit);
  ad = agAgi;
  isaret = agDenemeIsaret;
  return agAgiVar && (!agAgi.empty() || agAsil == 1); // without a name: only the real chain, known by its first block
}
static bool agAdiGecerli(const std::string& a) {
  if (a.size() > 32) return false;
  for (char c : a)
    if (!((c >= 'a' && c <= 'z') || (c >= '0' && c <= '9') || c == '-')) return false;
  return true;
}
// Is it a test network, whose JJ have no value? The only place that says so. A chain without a name never is one, whatever its node says: the real chain has none
static bool denemeAgiMi(const std::string& ad, bool isaret) { return !ad.empty() && (isaret || ad.find("-test-") != std::string::npos); }
static bool agDenemeMi() { // of the network listened to now: for the notes that ask for nothing
  std::string ad;
  bool isaret;
  return agAdiBu(ad, isaret) && denemeAgiMi(ad, isaret);
}
// Where a piece of work goes: this keystore, of this network, at this node, with this account. Taken once, when it is put on the screen: with the terms, with the form of the
// swap desk, below a password before its first letter; work that asks for nothing takes it when it begins. From there on it travels with the work. If another place is chosen
// by the time of the press, nothing is done; and the wallet program refuses if the node or the keystore says another network (--expect-network).
// A window that asks for a yes shows this object and nothing else about network, account, keystore or node. texts.py looks at that, by a list of what such a window may read
struct KasaYeri {
  std::wstring yol; // empty: no wallet, the network is not known
  std::string ag;   // empty: the chain without a name
  bool belli = false; // is the network known
  bool deneme = false; // a test network (denemeAgiMi)
  int kapi = 0, hesap = 0;
  bool operator==(const KasaYeri& o) const { return yol == o.yol && ag == o.ag && belli == o.belli && deneme == o.deneme && kapi == o.kapi && hesap == o.hesap; }
};
static int hesapNo();
static KasaYeri simdikiKasa() {
  KasaYeri y;
  y.kapi = agKapi;
  y.hesap = hesapNo();
  bool isaret;
  y.belli = agAdiBu(y.ag, isaret) && agAdiGecerli(y.ag);
  if (!y.belli) y.ag.clear();
  y.deneme = y.belli && denemeAgiMi(y.ag, isaret);
  std::wstring k = agKlasor.empty() ? kasaDosyasi() : agKlasor + L"\\";
  if (!denemeKasa.empty()) y.yol = denemeKasa;
  else if (y.belli && !k.empty()) {
    k = k.substr(0, k.find_last_of(L'\\'));
    y.yol = y.ag.empty() ? k + L"\\cuzdan.json" : k + L"\\cuzdanlar\\" + yolu(ham(y.ag)) + L".json";
  }
  return y;
}
static std::wstring cuzdanKasasi() { return simdikiKasa().yol; }
static bool kasasiYok(const KasaYeri& y) { return !y.yol.empty() && GetFileAttributesW(y.yol.c_str()) == INVALID_FILE_ATTRIBUTES; } // the network is known and has no wallet yet
static bool kasaYok() { return kasasiYok(simdikiKasa()); }
// the network, as every window that asks for a yes says it
static std::string dar(const std::wstring& w);
static std::wstring agYazi(const KasaYeri& y) {
  const std::wstring s = !y.belli       ? std::wstring(D(L"Ağ bilinmiyor."))
                         : y.ag.empty() ? std::wstring(D(L"Ağ: ilk JJ ağı. Deneme ağı değil."))
                         : y.deneme     ? D(L"Deneme ağı (") + genis(y.ag, 40) + D(L"): buradaki JJ'lerin para değeri yok.")
                                        : D(L"Ağ: ") + genis(y.ag, 40) + D(L". Deneme ağı olarak işaretli değil.");
  gunluk("ag yazisi: %s", dar(s).c_str());
  return s;
}
static std::wstring tohumDosyasi;
static HFONT kYazi = nullptr;
enum { K_SEC = 101, K_P1, K_P2, K_GOSTER, K_KUR, K_VAZGEC, K_SINA };
// the program that does the wallet's work: jjnet (0.2.0 and later), see program.h
static std::wstring denemeCuzdan; // check build (--cuzdan-programi): to try a newly built wallet program
static Komut jjnetKomutu(std::vector<std::wstring> l = {}) {
  l.insert(l.begin(), denemeCuzdan.empty() ? jjnetYolu() : denemeCuzdan);
  return Komut(l);
}
static std::wstring kasaDosyasi() {
  wchar_t y[MAX_PATH];
  if (FAILED(SHGetFolderPathW(nullptr, CSIDL_PROFILE, nullptr, 0, y))) return L"";
  return std::wstring(y) + L"\\JJ\\cuzdan.json";
}
static std::string dar(const std::wstring& w) {
  int n = WideCharToMultiByte(CP_UTF8, 0, w.c_str(), (int)w.size(), nullptr, 0, nullptr, nullptr);
  std::string k(n, 0);
  if (n) WideCharToMultiByte(CP_UTF8, 0, w.c_str(), (int)w.size(), &k[0], n, nullptr, nullptr);
  return k;
}
// ---- text from outside. It comes as bytes (std::string), and there are only two ways from bytes to std::wstring, which is what every drawing function, window text, menu and notice takes:
// `genis` for one line and `genisMetin` for a text of several lines. Both show as a box what is not seen or changes the direction, and both have an end. What has to stay as it is (a path, a request,
// a comparison) comes out of `ham` as a type of its own, which no drawing function takes. texts.py sees to it that there is no third way.
static const struct {
  uint32_t ilk, son;
  int tur;
} GORUNMEZ[] = {
#include "unseen.h"
};
static int gorunmezTur(uint32_t c) { // -1: an ordinary character
  for (const auto& g : GORUNMEZ)
    if (c >= g.ilk && c <= g.son) return g.tur;
  return -1;
}
static uint32_t harfAl(const std::wstring& w, size_t i, size_t& n) { // the character at i, and how many places it takes
  n = 1;
  if (w[i] >= 0xD800 && w[i] <= 0xDBFF && i + 1 < w.size() && w[i + 1] >= 0xDC00 && w[i + 1] <= 0xDFFF) {
    n = 2;
    return 0x10000 + ((w[i] - 0xD800u) << 10) + (w[i + 1] - 0xDC00u);
  }
  return w[i];
}
static std::wstring yabanci(std::wstring w) {
  for (size_t i = 0, n; i < w.size(); i += n)
    if (!gorunmezTur(harfAl(w, i, n)))
      for (size_t k = 0; k < n; k++) w[i + k] = 0x25AF;
  return w;
}
static Ham ham(const std::string& k) {
  int n = MultiByteToWideChar(CP_UTF8, 0, k.c_str(), (int)k.size(), nullptr, 0);
  Ham w(std::wstring(n, 0));
  if (n) MultiByteToWideChar(CP_UTF8, 0, k.c_str(), (int)k.size(), &w.y[0], n);
  return w;
}
static std::string bastan(const std::string& k, size_t en) { // the first bytes, never the half of a letter
  if (k.size() <= en) return k;
  while (en && ((unsigned char)k[en] & 0xC0) == 0x80) en--;
  return k.substr(0, en);
}
static std::wstring kisalt(std::wstring w, size_t en) {
  if (w.size() <= en) return w;
  w.resize(en - 1);
  if (w.back() >= 0xD800 && w.back() <= 0xDBFF) w.pop_back();
  return w + L"\u2026";
}
static std::wstring genisMetin(const Ham& h, size_t en) { return kisalt(yabanci(h.y), en); }
static std::wstring genisMetin(const std::string& k, size_t en) { return genisMetin(ham(bastan(k, en * 4)), en); }
static std::wstring genis(const std::string& k, size_t en) { return genis(ham(bastan(k, en * 4)), en); }
static std::wstring genis(const Ham& h, size_t en) { // a line break would hide what comes after it
  std::wstring w = genisMetin(h, en);
  for (wchar_t& c : w)
    if (c == L'\n' || c == L'\r' || c == L'\t') c = L' ';
  return w;
}
// Is this text seen exactly as it is? What a site wants to have signed or sent is refused otherwise: what is signed is what was shown, byte for byte. The same rule as in the wallet program
// (src/wallet_cli/shown.rs): nothing unseen, no space that is not the common one, and one direction only, so that the order on the screen is the order of the text
static bool aynenGorunur(const std::string& k, size_t en, bool cokSatir) {
  if (k.size() > en || k.find_first_of(cokSatir ? "\r\t" : "\r\t\n") != std::string::npos) return false;
  const Ham h = ham(k);
  const std::wstring& w = h.y;
  if (dar(w) != k) return false;
  bool sagdan = false, soldan = false;
  for (size_t i = 0, n; i < w.size(); i += n) {
    const uint32_t c = harfAl(w, i, n);
    const int t = gorunmezTur(c);
    if (t == 0 || t == 1 || t == 3) return false;
    if (t == 2) sagdan = true;
    else if (c > 0x7F || !strchr(" \n.,!?:;'\"-", (int)c)) soldan = true;
  }
  return !(sagdan && soldan);
}
static std::string tekSatir(std::string s) {
  for (char& c : s)
    if (c == '\n' || c == '\r' || c == '\t') c = ' ';
  return s;
}
// for a text box: every line break the way Windows wants it. A carriage return alone becomes a visible box
static std::wstring satirlar(const std::wstring& w) {
  std::wstring o;
  for (size_t i = 0; i < w.size(); i++) {
    if (w[i] == L'\r' && i + 1 < w.size() && w[i + 1] == L'\n') continue;
    if (w[i] == L'\n') o += L"\r\n";
    else o += w[i] == L'\r' ? L'\x25AF' : w[i];
  }
  return o;
}
// ---- starting a program of ours. The child gets exactly the three handles named here and an environment of its own (JJ_INPUT=json: it reads one record of JSON), whatever other threads start at the same time
static std::vector<wchar_t> cevreYap(bool json) {
  std::vector<wchar_t> o;
  const std::wstring ek = L"JJ_INPUT=json";
  bool kondu = !json;
  auto koy = [&](const wchar_t* p) { o.insert(o.end(), p, p + wcslen(p) + 1); };
  LPWCH e = GetEnvironmentStringsW();
  for (const wchar_t* p = e; p && *p; p += wcslen(p) + 1) {
    if (!_wcsnicmp(p, L"JJ_INPUT=", 9)) continue;
    if (!kondu && *p != L'=' && _wcsicmp(p, ek.c_str()) > 0) {
      koy(ek.c_str());
      kondu = true;
    }
    koy(p);
  }
  if (e) FreeEnvironmentStringsW(e);
  if (!kondu) koy(ek.c_str());
  if (o.empty()) o.push_back(0);
  o.push_back(0);
  return o;
}
static bool surecAc(const Komut& k, bool json, HANDLE gir, HANDLE cik, HANDLE hat, DWORD bayrak, PROCESS_INFORMATION& pi) {
  std::vector<HANDLE> l;
  for (HANDLE h : {gir, cik, hat})
    if (h && h != INVALID_HANDLE_VALUE && std::find(l.begin(), l.end(), h) == l.end()) {
      SetHandleInformation(h, HANDLE_FLAG_INHERIT, HANDLE_FLAG_INHERIT);
      l.push_back(h);
    }
  std::wstring komut = k.satir();
  SIZE_T n = 0;
  InitializeProcThreadAttributeList(nullptr, 1, 0, &n);
  std::vector<BYTE> yer(n);
  auto* liste = (LPPROC_THREAD_ATTRIBUTE_LIST)yer.data();
  if (l.empty() || !InitializeProcThreadAttributeList(liste, 1, 0, &n)) return false;
  bool oldu = false;
  if (UpdateProcThreadAttribute(liste, 0, PROC_THREAD_ATTRIBUTE_HANDLE_LIST, l.data(), l.size() * sizeof(HANDLE), nullptr, nullptr)) {
    STARTUPINFOEXW si{};
    si.StartupInfo.cb = sizeof si;
    si.StartupInfo.dwFlags = STARTF_USESTDHANDLES;
    si.StartupInfo.hStdInput = gir;
    si.StartupInfo.hStdOutput = cik;
    si.StartupInfo.hStdError = hat;
    si.lpAttributeList = liste;
    std::vector<wchar_t> cevre = cevreYap(json);
    oldu = CreateProcessW(nullptr, &komut[0], nullptr, nullptr, TRUE, bayrak | CREATE_NO_WINDOW | EXTENDED_STARTUPINFO_PRESENT | CREATE_UNICODE_ENVIRONMENT,
                          cevre.data(), nullptr, &si.StartupInfo, &pi) != 0;
  }
  DeleteProcThreadAttributeList(liste);
  return oldu;
}
// how long the wallet program may take: most work is seconds, a stamp minutes; buying a name waits for blocks, a site can be large
static int denemeSure = 0; // check build (--cuzdan-suresi)
static DWORD enCokSure(const std::string& girdi) {
  if (denemeSure) return (DWORD)denemeSure;
  if (girdi.find("\"kalan\":[\"name-register\"") != std::string::npos) return 3 * 3600000;
  if (girdi.find("\"kalan\":[\"site-publish\"") != std::string::npos) return 3600000;
  return 600000;
}
static std::string calistirIs(const Komut& komut, const std::string& girdi, DWORD& kod);
// The program ends with 0 to 3 by itself; anything else is a crash, or somebody ended it. The user reads the sentence of the job, the log says what it was
static void cikisYaz(const std::string& is, DWORD kod) {
  if (kod == STILL_ACTIVE) kayit("cuzdan: %s: cikti bitti, ama program hala calisiyor", is.c_str());
  else if (kod > 3) kayit("cuzdan: %s: program kendi bitmedi, cikis kodu 0x%08lx", is.c_str(), kod);
}
static std::string isAdi(const Komut& komut, const std::string& girdi) { // the word of the command and nothing after it: that can be an address or a text
  if (girdi.empty()) return komut.is;
  const std::vector<std::string> k = jsonDizi(jsonAlan(girdi, 0, "kalan"));
  return k.empty() ? "?" : harfRakam("{\"is\":" + k[0] + "}", "is");
}
static std::string calistir(const Komut& komut, const std::string& girdi, DWORD& kod) {
  std::string c;
  arkada([&] { c = calistirIs(komut, girdi, kod); });
  return c;
}
static std::string calistirIs(const Komut& komut, const std::string& girdi, DWORD& kod) { // girdi: the record of JSON, or empty for a command line
  HANDLE gOku = nullptr, gYaz = nullptr, cOku = nullptr, cYaz = nullptr;
  kod = 999;
  if (!CreatePipe(&gOku, &gYaz, nullptr, (DWORD)girdi.size() + 4096)) return D("HATA: Cüzdan programıyla bağlantı kurulamadı; yeniden dene.");
  if (!CreatePipe(&cOku, &cYaz, nullptr, 65536)) {
    CloseHandle(gOku);
    CloseHandle(gYaz);
    return D("HATA: Cüzdan programıyla bağlantı kurulamadı; yeniden dene.");
  }
  PROCESS_INFORMATION pi{};
  const bool oldu = surecAc(komut, !girdi.empty(), gOku, cYaz, cYaz, 0, pi);
  CloseHandle(gOku);
  CloseHandle(cYaz);
  if (!oldu) {
    CloseHandle(gYaz);
    CloseHandle(cOku);
    return D("HATA: Cüzdan programı açılamadı. Bu programın yanında jjnet.exe var mı?");
  }
  DWORD n = 0;
  WriteFile(gYaz, girdi.data(), (DWORD)girdi.size(), &n, nullptr); // the pipe is as large as the record: this does not wait for the program
  CloseHandle(gYaz);
  std::string cikti;
  char t[8192];
  const ULONGLONG bit = GetTickCount64() + enCokSure(girdi);
  bool durduruldu = false;
  for (bool bitti = false;;) {
    DWORD var = 0;
    if (!PeekNamedPipe(cOku, nullptr, 0, nullptr, &var, nullptr)) break;
    if (var) {
      if (!ReadFile(cOku, t, std::min<DWORD>(var, sizeof t), &n, nullptr) || !n) break;
      cikti.append(t, n);
    } else if (bitti) break;
    else bitti = WaitForSingleObject(pi.hProcess, 15) == WAIT_OBJECT_0; // once more round the loop: what it wrote last
    if (GetTickCount64() > bit || cikti.size() > EN_COK_CEVAP) {
      durduruldu = true;
      TerminateProcess(pi.hProcess, 998);
      break;
    }
  }
  SecureZeroMemory(t, sizeof t);
  CloseHandle(cOku);
  WaitForSingleObject(pi.hProcess, 10000);
  GetExitCodeProcess(pi.hProcess, &kod);
  CloseHandle(pi.hProcess);
  CloseHandle(pi.hThread);
  if (durduruldu) {
    kod = 998;
    kayit("cuzdan: %s: program cevap vermedi, durduruldu", isAdi(komut, girdi).c_str());
    return D("HATA: Cüzdan programı bitmedi ve durduruldu. Bir şeyin gönderilip gönderilmediği bilinmiyor; yeniden denemeden önce Hareketler'e bak.");
  }
  cikisYaz(isAdi(komut, girdi), kod);
  return cikti;
}
// ---- the wallet program (jjnet) writes English; here its lines become Turkish. In a pattern * is any text; in the translation {1} is that text itself, {k1} the Turkish for the node's refusal code.
// An unknown error is not shown raw: a general sentence is written and the original goes to the log. A new error sentence in jjnet has to be added here too.
struct Ceviri {
  const char* en;
  const char* tr;
};
static const Ceviri RET_KODU[] = {
    // short codes of the node (/tx "sonuc", /file /site /mail /envelope "hata")
    {"balance", "bakiyen yetmiyor"},
    {"amount", "miktar geçersiz"},
    {"recipient", "alıcı adresi geçersiz"},
    {"fee", "ağ ücreti en az tutarın altında"},
    {"seq", "işlem sırası tutmadı; bir dakika sonra yeniden dene"},
    {"sig", "imza doğrulanamadı"},
    {"network", "işlem bu ağa ait değil; düğüm başka bir JJ ağında"},
    {"kind", "ağ bu işlem türünü şu an kabul etmiyor"},
    {"format", "işlemin biçimi geçersiz"},
    {"name-format", "isim kurallara uymuyor (küçük harf, rakam ve tire)"},
    {"name-taken", "isim başkasının"},
    {"name-owner", "isim bu hesabın değil ya da süresi dolmuş"},
    {"queue-full", "ağ şu an yoğun, sıra dolu; biraz sonra yeniden dene"},
    {"queue-per-sender", "blok bekleyen çok fazla işlemin var; birkaç dakika sonra yeniden dene"},
    {"free-limit", "ücretsiz kayıt sınırına ulaştın; biraz sonra yeniden dene"},
    {"free-full", "ücretsiz kayıt sırası dolu; biraz sonra yeniden dene"},
    {"commit-exists", "bu isim için bekleyen bir ön kaydın zaten var"},
    {"too-many-commits", "tamamlanmamış çok fazla isim ön kaydın var; önce onları bitir"},
    {"deposit-low", "depozito bu isim için yetersiz"},
    {"name-commit", "isim ön kaydı bulunamadı ya da süresi geçti; ismi yeniden al"},
    {"bond-exists", "bu düğümün üyelik teminatı zaten var"},
    {"bond-excluded", "bu düğüm üyelikten çıkarılmış"},
    {"no-bond", "bu düğümün üyelik teminatı yok"},
    {"bond-unbonding", "üyelik teminatı zaten geri alınıyor"},
    {"unauthorized", "bu iş için yetki yok"},
    {"reward", "ödül adresi geçersiz"},
    {"work", "iş türü geçersiz"},
    {"stamp", "iş damgası geçersiz; yeniden dene"},
    {"missing-file", "sitenin bazı dosyaları düğüme ulaşmadı; yeniden yayınla"},
    {"no-quota",
     "bu boyda bir site için hesabında yeterli JJ durmuyor (her 8 MB için 1 JJ; geçerli bir isim ilk 1 JJ yerine geçer, bu JJ harcanmaz)"},
    {"not-listed", "dosya sitenin listesinde yok"},
    {"old-version", "düğümde bu sitenin daha yeni bir hali var; bilgisayarının saati doğru mu?"},
    {"not-owner", "imza bu hesaba ait değil"},
    {"too-large", "boyutu sınırı aşıyor"},
    {"size", "dosya boş ya da çok büyük"},
    {"boy", "boyutu sınırı aşıyor"},
    {"yol", "dosya adı kabul edilmiyor (çok uzun ya da geçersiz karakter var)"},
    {"content-type", "dosya türü kabul edilmiyor"},
    {"full", "düğümün deposu dolu; sonra yeniden dene"},
    {"mailbox-full", "alıcının kutusu dolu"},
    {"expired", "kaydın süresi dolmuş; bilgisayarının saati doğru mu?"},
    {"exists", "bu kayıt zaten var"},
    {"invalid", "kayıt geçersiz"},
    {"broken", "kayıt bozuk"},
    {"closed", "bu iş düğümde kapalı"},
    {"opening", "düğüm hâlâ açılıyor; biraz sonra yeniden dene"},
    {"busy", "düğüm meşgul; biraz sonra yeniden dene"},
    {"timeout", "düğüm zamanında cevap vermedi; yeniden dene"},
    {"time", "kaydın zamanı geçersiz; bilgisayarının saati doğru mu?"},
    {"no-name", "böyle bir isim yok"},
    {"unreadable", "öteki ağ şu an okunamadı; sonra yeniden dene"},
    {"bridge-off", "isim köprüsü bu düğümde kapalı"},
};
// A sentence of our own programs that is not known here goes to the log as far as it is certainly their own: up to the first quote, colon or figure. What follows (a name, a path, the words of a node) is only counted
static std::atomic<bool> ciktiGizli{false};
static std::string kendiSozu(std::string s) {
  if (s.rfind("ERROR: ", 0) == 0) s = s.substr(7);
  size_t n = 0;
  while (n < s.size() && n < 80 && (isalpha((unsigned char)s[n]) || s[n] == ' ' || s[n] == ',')) n++;
  if (n < s.size()) // the last word can be the beginning of a name
    while (n && s[n - 1] != ' ') n--;
  return s.substr(0, n) + "(" + std::to_string(s.size()) + ")";
}
static void cuzdanKaydi(const char* ne, const std::string& s) {
  if (ciktiGizli) kayit("cuzdan: taninmayan %s (icinde gizli bilgi var, yazilmadi)", ne);
  else kayit("cuzdan: taninmayan %s: %s", ne, kendiSozu(s).c_str());
}
// the error of our programs: the rest of a line that BEGINS with "ERROR: "; the same letters inside a line are somebody's text
static std::string hataSatiri(const std::string& c) {
  for (size_t i = 0; i < c.size();) {
    const size_t j = std::min(c.find_first_of("\r\n", i), c.size());
    if (c.compare(i, 7, "ERROR: ") == 0) return c.substr(i + 7, j - i - 7);
    i = j + 1;
  }
  return "";
}
static const Ceviri HATA_CUMLE[] = {
    // the rest of an "ERROR: " line; the upper ones are tried first
    {"wrong password", "Parola yanlış."},
    {"NOT KNOWN: *", "Düğüm bunu aldıktan sonra cevap vermedi. Gidip gitmediği bilinmiyor; yeniden denemeden önce Hareketler'e bak."},
    {"cannot reach node: *", "Düğüme ulaşılamadı. JJ ağı bu bilgisayarda çalışıyor mu?"},
    {"cannot reach the node: *", "Düğüme ulaşılamadı. JJ ağı bu bilgisayarda çalışıyor mu?"},
    {"commands: *", "Bu programın yanındaki jjnet.exe eski; bu iş için yenisi gerekiyor."},
    {"the fee changed: the node now asks for * JJ, you agreed to * JJ*",
     "Ağ ücreti değişti: düğüm şimdi {1} JJ istiyor, sen {2} JJ'yi onayladın. Hiçbir şey gönderilmedi."},
    {"the node asks for a network fee of * JJ, *", "Düğüm {1} JJ ağ ücreti istiyor. Bu ücret onaylanmadığı için hiçbir şey gönderilmedi."},
    {"the fee was not accepted*", "Ağ ücreti onaylanmadı. Hiçbir şey gönderilmedi."},
    {"--fee must be a JJ amount *", "Ağ ücreti okunamadı. Hiçbir şey gönderilmedi."},
    {"keystore scrypt cost is above *", "Kasa dosyası beklenen biçimde değil; açılmadı."},
    {"cannot write *: *", "Dosya yazılamadı: {1}"},
    // buying a name in two steps (rule nameCommitHeight)
    {"*.jj belongs to *: it expires at block *, stays in grace (only its owner can renew it) until block *, and is free from block *",
     "{1}.jj başkasının: {2}. Süresi {3}. blokta doluyor; {5}. bloktan itibaren alınabilir."},
    {"*.jj belongs to * until block *; it is free from block *", "{1}.jj başkasının: {2}. {4}. bloktan itibaren alınabilir."},
    {"node rejected the commitment: insufficient balance (* JJ deposit + * JJ fee needed)",
     "Bakiyen yetmiyor: {1} JJ depozito ve {2} JJ ağ ücreti gerekiyor."},
    {"node rejected the commitment: *", "Düğüm ön kaydı kabul etmedi: {k1}."},
    {"node rejected it: insufficient balance (* JJ needed) (the commitment is kept in *",
     "Bakiyen yetmiyor; bu isim için {1} JJ gerekiyor. Ön kaydın duruyor; bakiyen yetince aynı ismi yeniden al."},
    {"node rejected it: * (the commitment is kept in *", "Düğüm kabul etmedi: {k1}. Ön kaydın duruyor; aynı ismi yeniden almayı dene."},
    {"the commitment is neither pending nor in a recent block *", "İsim ön kaydı ağda bulunamadı. Aynı ismi yeniden al."},
    {"*.jj was registered first by *; your deposit is refunded *",
     "{1}.jj ismini senden önce {2} aldı. Depozitonun tamamı sonraki blokta geri gelir; yalnız ön kaydın ağ ücreti gitti."},
    {"no keystore: ?  *", "Düğüm cevap vermiyor. Hangi ağ olduğu bilinmeden cüzdan açılmaz."},
    {"no keystore: *", "Bu ağda henüz cüzdanın yok. Önce cüzdanını kur."},
    {"OTHER NETWORK: this keystore names no network*",
     "Bu cüzdanın hangi ağa ait olduğu yazılı değil; adı olan bir ağda açılmaz. Hiçbir şey gönderilmedi. Bu ağ için ayrı bir cüzdan kur."},
    {"OTHER NETWORK: *", "Bu cüzdan başka bir ağa ait. Hiçbir şey gönderilmedi."},
    {"keystore file is broken", "Kasa dosyası bozuk."},
    {"keystore is broken", "Kasa dosyası bozuk."},
    {"old keystore file is broken", "Eski kasa dosyası bozuk."},
    {"the derived address does not match the keystore*", "Kasada bu numarada bir hesap yok ya da kasa dosyası bozuk."},
    {"no such account in the keystore", "Kasada bu numarada bir hesap yok."},
    {"this computer already has a JJ keystore: *", "Bu bilgisayarda zaten bir JJ kasası var; üstüne yazılmaz."},
    {"file not found: *", "Dosya okunamadı: {1}"},
    // a file with the 24 words that is refused. wallet_cli.rs, mnemonic_from_file; nothing of the file is in these
    {"line * of the file holds something that is neither a word of the list nor a number from 1 to 24*",
     "Dosyanın {1}. satırında listedeki kelimelerden ya da 1-24 arası sayılardan olmayan bir şey var: başlık, not, görünmeyen bir işaret ya da yanlış yazılmış bir kelime. O satırı yeniden yaz."},
    {"the file holds fewer than 24 words*",
     "Dosyada 24 kelimeden az var. Cüzdanın 24 kelimesinin hepsi dosyada olmalı."},
    {"the file holds more than 24 words*",
     "Dosyada 24 kelimeden fazla var. Yalnız bir cüzdanın 24 kelimesini bırak; listedeki kelimelerden oluşan bir başlık da sayılır."},
    {"some words in the file have a number before them and others do not*",
     "Dosyada bazı kelimelerin önünde numara var, bazılarında yok. Her kelimenin önüne numarasını yaz (1, cüzdanın gösterdiği ilk kelime)."},
    {"the number * stands before two different words in the file*",
     "Dosyada {1} numarası iki ayrı kelimenin önünde duruyor. Yalnız bir cüzdanın 24 kelimesini bırak."},
    {"no word in the file has the number *. Each*",
     "Dosyada {1} numaralı kelime yok. 1 ile 24 arasındaki her numaranın kelimesi olmalı."},
    {"no word stands behind the number * in the file*",
     "Dosyada {1} numarasından sonra kelime gelmiyor. Her numara kendi kelimesinin önünde durmalı; dosyada başka sayı olmamalı."},
    {"several words stand on several lines*",
     "Birden çok satırda yan yana kelimeler var, bu yüzden sıraları belli değil. Cüzdanın gösterdiği sırayla her satıra bir kelime yaz ya da her kelimenin önüne numarasını koy."},
    {"the 24 words in the file do not belong together*",
     "Dosyadaki 24 kelime birbirini tutmuyor: biri yanlış ya da sıra başka. Sütunlardan yazdıysan sıra yukarıdan aşağı da olabilir, soldan sağa da. Tahmin etme; yazdığın kâğıda bak."},
    {"the file is not plain text in UTF-8*",
     "Dosya düz metin (UTF-8) değil. Word gibi bir programın belgesi okunmaz; kelimeleri düz metin olarak kaydet."},
    {"no valid 24 words found in the file*", "Dosyada geçerli 24 kelime bulunamadı (kelimeler eksiksiz ve sırayla olmalı)."},
    {"wrong number of words", "Kelime sayısı yanlış; 24 kelime olmalı."},
    {"the words do not match (bad checksum)", "Kelimeler birbirini tutmuyor; biri yanlış ya da sırası karışmış."},
    {"a word is not in the list", "Kelimelerden biri listede yok."},
    {"these words do not give the address in the old keystore*", "Bu kelimeler eski kasanın adresini vermiyor; kasa kurulmadı."},
    {"the password must be at least 8 characters", "Parola en az 8 karakter olmalı."},
    {"the two passwords do not match", "İki parola aynı değil."},
    {"invalid recipient address *", "Alıcı adresi geçersiz: bir harf yanlış ya da eksik. Hiçbir şey gönderilmedi."},
    {"invalid recipient: *", "Alıcı geçersiz: bir isim ya da jj1 ile başlayan bir adres yaz. Hiçbir şey gönderilmedi."},
    {"* is bound to JJ but the binding is suspended: *",
     "{1} JJ'ye bağlı ama bağ askıda: düğüm, ismin sahibini kendi ağında doğrulayamadı. Hiçbir şey gönderilmedi; sonra yeniden dene."},
    {"* is not bound to JJ *", "{1} JJ'ye bağlı değil (sahibi bir JJ adresine bağlamamış ya da köprü bu düğümde kapalı). Hiçbir şey gönderilmedi."},
    {"no name * is registered. Nothing was sent.", "{1} diye kayıtlı bir isim yok. Hiçbir şey gönderilmedi."},
    {"the recipient has no mailbox yet *", "Alıcının posta kutusu henüz yok. İsim alınca ya da mesajlarını bir kez okuyunca kutusu açılır."},
    {"the recipient's mailbox is broken", "Alıcının posta kutusu kaydı bozuk."},
    {"usage: send *", "Miktar geçersiz. Örnek: 12,5 (binlik ayırmak için nokta kullanma)."},
    {"usage: msg-send *", "Alıcıyı ve mesajı yaz."},
    {"usage: mail-send *", "Alıcıyı ve mailin metnini yaz."},
    {"usage: name-transfer *", "Devredilecek ismi ve yeni sahibini yaz. İsimde küçük harf, rakam ve tire olur."},
    {"usage: site-publish *", "Klasör ya da dosya bulunamadı."},
    {"usage: page-write *", "Başlığı ve yazıyı yaz."},
    {"insufficient balance (amount + * JJ fee needed)", "Bakiyen yetmiyor (miktara ek olarak {1} JJ ağ ücreti gerekir)."},
    {"node rejected the transaction: insufficient balance (amount + * JJ fee needed)",
     "Bakiyen yetmiyor (miktara ek olarak {1} JJ ağ ücreti gerekir)."},
    {"node rejected it: insufficient balance (* JJ needed)", "Bakiyen yetmiyor; bu isim için {1} JJ gerekiyor."},
    {"node rejected it: the name-transfer rule is not active yet (height *)", "İsim devri bu ağda {1}. bloktan sonra açılacak."},
    {"node rejected the transaction: *", "Düğüm işlemi kabul etmedi: {k1}."},
    {"node rejected the payment: *", "Düğüm ödemeyi kabul etmedi: {k1}."},
    {"node rejected it: *", "Düğüm kabul etmedi: {k1}."},
    {"node rejected the file: *", "Düğüm dosyayı kabul etmedi: {k1}."},
    {"node rejected the site: *", "Düğüm siteyi kabul etmedi: {k1}."},
    {"node rejected the mail: *", "Düğüm maili kabul etmedi: {k1}."},
    {"node rejected the message: *", "Düğüm mesajı kabul etmedi: {k1}."},
    {"a name has lowercase letters, digits and hyphens*", "İsimde yalnız küçük harf, rakam ve tire olur; en çok 32 karakter."},
    {"*.jj belongs to someone else: *", "{1}.jj başkasının: {2}"},
    {"*.jj is not registered", "{1}.jj kayıtlı değil."},
    {"this network has no name-transfer rule", "Bu ağda isim devri yok."},
    {"*.jj does not belong to this account (account 0); owner: *", "{1}.jj bu hesabın değil (Ana hesap). Sahibi: {2}"},
    {"*.jj does not belong to this account (account *); owner: *", "{1}.jj bu hesabın değil (hesap {2}). Sahibi: {3}"},
    {"the name is already on this account", "İsim zaten bu hesapta."},
    {"no index.html in the folder *", "Klasörde index.html yok. Sitenin açılış sayfası bu adla olmalı."},
    {"a site can have at most * files (this folder has *)", "Bir sitede en çok {1} dosya olabilir; bu klasörde {2} var."},
    {"*: a file can be at most * MB", "{1}: bir dosya en çok {2} MB olabilir."},
    {"a site can be at most * MB (this one is * MB)", "Bir site en çok {1} MB olabilir; bu {2} MB."},
    {"recipient and text required", "Alıcı ve metin gerekli."},
    {"recipient and amount required", "Alıcı ve miktar gerekli."},
    {"the recipient is your own account", "Alıcı kendi hesabın."},
    {"text to sign and site required", "İmzalanacak yazı boş."},
    {"unknown job", "Site bilinmeyen bir iş istedi."},
    {"the request is not JSON, or a key stands in it twice*", "Sitenin isteği okunamadı. Hiçbir şey yapılmadı."},
    {"a request of this kind has exactly these fields*", "Sitenin isteği beklenen biçimde değil. Hiçbir şey yapılmadı."},
    {"a payment for a site needs the fee*", "Ağ ücreti onaylanmadığı için hiçbir şey gönderilmedi."},
    {"input is not JSON, or a key stands in it twice", "Cüzdan programı isteği okuyamadı. Hiçbir şey yapılmadı."},
    {"the network fee has changed since the terms were shown*", "Ağ ücreti şartlar gösterildikten sonra değişti. Hiçbir şey kilitlenmedi; yeni şartlara bak."},
    {"* (os error *)", "Dosya okunamadı ya da yazılamadı (Windows hatası {2})."},
    {"the node gave an address that is none*", "Düğüm geçersiz bir adres verdi. Hiçbir şey gönderilmedi."},
    {"the node's answer cannot be read", "Düğümün cevabı okunamadı; biraz sonra yeniden dene."},
    {"cipher", "Kasa şifrelenemedi; yeniden dene."},
    {"* (the commitment is kept in *", "İsim alma yarım kaldı; ön kaydın duruyor. Aynı ismi yeniden al."},
};
static const Ceviri SONUC_CUMLE[] = {
    // lines of work that succeeded (lines with an empty translation are not shown)
    {"step 1/2: *", ""},
    {"commitment is * blocks deep *", ""},
    {"commitment mined in block *", ""},
    {"waiting for the commitment *", ""},
    {"resuming the earlier commitment *", ""},
    {"the earlier commitment is no longer usable*", ""},
    {"step 2/2: *.jj revealed (* JJ burned, *",
     "{1}.jj için kayıt gönderildi; {2} JJ yakılır. Bir sonraki blokta senin olur. O arada başkası aldıysa depoziton geri gelir."},
    {"earlier commitment revealed for *.jj * (* JJ burned); *",
     "{1}.jj için yarım kalan kayıt tamamlandı; {3} JJ yakılır. Bir sonraki blokta senin olur. O arada başkası aldıysa depoziton geri gelir."},
    {"sent: * JJ -> *  (fee * JJ)  (processed in the next block)", "Gönderildi: {1} JJ, alıcı {2}. Ağ ücreti {3} JJ. Bir sonraki blokta işlenir."},
    {"sent: * JJ -> *  (processed in the next block)", "Gönderildi: {1} JJ, alıcı {2}. Bir sonraki blokta işlenir."},
    {"*.jj is yours (* JJ burned; processed in the next block). Your page: *", "{1}.jj senin oldu. {2} JJ yakıldı; bir sonraki blokta işlenir."},
    {"*.jj extended by one year (* JJ burned; processed in the next block). Your page: *",
     "{1}.jj bir yıl uzatıldı. {2} JJ yakıldı; bir sonraki blokta işlenir."},
    {"*.jj transferred -> *  (fee * JJ; processed in the next block)",
     "{1}.jj devredildi. Yeni sahibi: {2}. Ağ ücreti {3} JJ; bir sonraki blokta işlenir."},
    {"message sent -> *", "Mesaj gönderildi: {1}"},
    {"mail delivered -> *", "Mail bırakıldı: {1}"},
    {"no messages", "Mesaj yok."},
    {"no mail in the mailbox", "Kutuda mail yok."},
    {"your mailbox is open. Your mail address: *", "Posta kutun açık. Mail adresin: {1}"},
    {"Your site is live (* files, * KB). Address: *", "Siten yayında ({1} dosya, {2} KB). Adresi: {3}"},
    {"Your page is live. Address: *", "Sayfan yayında. Adresi: {1}"},
    {"You have no name yet. *", "Henüz ismin yok. Bir isim yaz, parolanı gir, al."},
    {"WARNING: the name *.jj expires in * days (account 0); *",
     "UYARI: {1}.jj isminin süresi {2} gün sonra doluyor (Ana hesap). Uzatmak için aynı ismi yeniden al."},
    {"WARNING: the name *.jj expires in * days (account *); *",
     "UYARI: {1}.jj isminin süresi {2} gün sonra doluyor (hesap {3}). Uzatmak için aynı ismi yeniden al."},
    {"note: * could not be re-verified on its network just now *",
     "Not: {1} şu an kendi ağında yeniden doğrulanamadı; bağlı olduğu JJ adresine gönderiliyor."},
    {"The words give the address of the old keystore: same wallet.", "Kelimeler eski kasanın adresini veriyor: aynı cüzdan."},
    {"Keystore ready: *", "Kasan hazır: {1}"},
    {"Your JJ address (account 0): *", "JJ adresin (Ana hesap): {1}"},
    {"Compare it with your address if you know it*", "Adresini biliyorsan bununla karşılaştır: başka kelimeler ya da başka bir sıra, başka bir cüzdan kurar."},
};
// Every * takes as little as it can and the last piece has to stand at the end: one pass, however long the line is.
static bool kalipTut(const char* l, const char* k, std::vector<std::string>& y) {
  const std::string_view s(l);
  std::string_view p(k);
  size_t yildiz = p.find('*');
  if (yildiz == p.npos) return s == p;
  if (s.substr(0, yildiz) != p.substr(0, yildiz)) return false;
  std::vector<std::string> o;
  size_t i = yildiz;
  for (p.remove_prefix(yildiz + 1);; p.remove_prefix(yildiz + 1)) {
    yildiz = p.find('*');
    const std::string_view parca = p.substr(0, yildiz);
    const size_t j = yildiz != p.npos ? s.find(parca, i) : s.size() >= i + parca.size() && s.substr(s.size() - parca.size()) == parca ? s.size() - parca.size() : s.npos;
    if (j == s.npos) return false;
    o.emplace_back(s.substr(i, j - i));
    if (yildiz == p.npos) break;
    i = j + parca.size();
  }
  y.insert(y.end(), o.begin(), o.end());
  return true;
}
// A pattern that begins with * names a file or a name first. Text of the node stands behind "node rejected ...: " and must not be able to fill our own sentences with words of its choice
static bool ilkDegerOlur(const char* kalip, const char* ceviri, const std::string& ilk) {
  if (kalip[0] != '*' || !strstr(ceviri, "{1}")) return true;
  return ilk.size() <= 260 && ilk.find(':') == std::string::npos && ilk.rfind("node ", 0) != 0 && ilk.find('"') == std::string::npos;
}
template <size_t N> static bool cevir(const std::string& l, const Ceviri (&t)[N], std::string& o) {
  for (const Ceviri& c : t) {
    std::vector<std::string> y;
    if (!kalipTut(l.c_str(), c.en, y) || (!y.empty() && !ilkDegerOlur(c.en, c.tr, y[0]))) continue;
    o.clear();
    for (const char* p = D(c.tr); *p; p++) {
      bool ret = p[0] == '{' && p[1] == 'k';
      const char* r = p + (ret ? 2 : 1);
      if (*p != '{' || !isdigit((unsigned char)*r) || (size_t)(*r - '1') >= y.size()) {
        o += *p;
        continue;
      }
      std::string v = tekSatir(y[(size_t)(*r - '1')]);
      if (v.size() > 300) {
        size_t n = 300;
        while (n && ((unsigned char)v[n] & 0xC0) == 0x80) n--; // not in the middle of a letter
        v = v.substr(0, n) + "…";
      }
      p = r + 1; // p is at '}' now
      if (ret) {
        if (v.size() > 1 && v[0] == '"') v = v.substr(1, v.size() - 2);
        const char* tr = nullptr;
        for (const Ceviri& k : RET_KODU)
          if (v == k.en) tr = D(k.tr);
        if (!tr) ::kayit("cuzdan: taninmayan ret kodu, %d karakter", (int)v.size());
        v = tr ? tr : D("nedeni bilinmiyor");
      }
      o += ret ? v : rakam(v);
    }
    return true;
  }
  return false;
}
static std::string agIstek(const wchar_t* yontem, const std::wstring& yol, const std::string& govde);
static std::string hataTurkce(const std::string& en) {
  std::string o;
  if (en.rfind("cannot reach ", 0) == 0) { // no node: the reason is written if it is known
    if (jsonCoz(jsonAlan(agIstek(L"GET", L"/status", ""), 0, "hata")) == "opening")
      return D("Düğüm açılıyor, zincir okunuyor. Birkaç dakika sonra yeniden dene.");
    AgNot n;
    if (acilamama(n)) return dar(n.kisa) + D(" Ne yapacağın “Ağın durumu” penceresinde yazıyor.");
  }
  if (cevir(en, HATA_CUMLE, o)) return o;
  cuzdanKaydi(D("hata"), en);
  return D("İş tamamlanamadı; ayrıntısı günlükte.");
}
// the whole output. Lines of lists (accounts, names, messages and mail) stay as they are: odaListeKur reads them; the text of messages and mail is not touched.
static std::string turkceCikti(const std::string& komut, const std::string& c, DWORD kod) {
  const bool kayit = !kod && (komut == "msg-read" || komut == "mail-read" || komut == "history");
  std::string s, o;
  size_t i = 0;
  while (i < c.size()) {
    size_t j = c.find('\n', i);
    if (j == std::string::npos) j = c.size();
    std::string l = c.substr(i, j - i);
    if (!l.empty() && l.back() == '\r') l.pop_back();
    i = j + 1;
    if (kayit && l != "no messages" && l != "no mail in the mailbox") {
      s += l + "\r\n";
      continue;
    }
    if (l.empty() || l.rfind("Keystore password", 0) == 0 || l.rfind("Type the password again", 0) == 0) continue;
    if (l.rfind("ERROR: ", 0) == 0) s += "HATA: " + hataTurkce(l.substr(7)) + "\r\n";
    else if ((kod >= 998 && l.rfind("HATA: ", 0) == 0) /* our own (calistirIs) */ || (komut == "balance" && (l.rfind("account ", 0) == 0 || l.rfind("chain height", 0) == 0)) ||
             (komut == "names" && l.find(".jj  (account ") != std::string::npos) || (komut == "address" && l.rfind("jj1", 0) == 0))
      s += l + "\r\n";
    else if (cevir(l, SONUC_CUMLE, o)) {
      if (!o.empty()) s += o + "\r\n";
    } else ::kayit("cuzdan: %s: taninmayan satir, %d karakter", komut.c_str(), (int)l.size()); // its content is not written: nobody knows what it is
  }
  if (s.empty() && kod) s = D("HATA: İş tamamlanamadı; ayrıntısı günlükte.\r\n");
  return s;
}
static int olc(int v) { return MulDiv(v, GetDpiForSystem(), 96); }
static CLSID pngKodlayici() {
  CLSID png{};
  UINT n = 0, boy = 0;
  Gdiplus::GetImageEncodersSize(&n, &boy);
  std::vector<BYTE> t(boy);
  auto* k = (Gdiplus::ImageCodecInfo*)t.data();
  Gdiplus::GetImageEncoders(n, boy, k);
  for (UINT i = 0; i < n; i++)
    if (!wcscmp(k[i].MimeType, L"image/png")) png = k[i].Clsid;
  return png;
}
