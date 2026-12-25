// The swap desk (opened from the amber room). Uses the panel windows and the helpers for wallet and amounts.
// Swaps are run by the wallet program's "swap-room": a process of its own that speaks JSON line by line (PROTOCOL.md, "Swaps for a program"). The password is given to the desk once, in the first line.
// Rules: · nothing is locked unless its terms were seen in this window and the amount given was typed again; the line sent carries the digest of the terms seen, and the wallet refuses any others
//        · only the sentences here reach the screen: from a received line come numbers, known codes, known names of coins and addresses of letters and digits; no text of the other side or of a server is shown
//        · test coins only (TAKAS_PARA) and only networks with a name · nothing is written on the picture
enum {
  TK_ILANLAR = 601,
  TK_TAKASLAR,
  TK_ILANVER,
  TK_ANA,
  TK_GIZLE,
  TK_MASA,
  TK_GERI,
  TK_YON,
  TK_PARA,
  TK_ONCE,
  TK_SONRA,
  TK_A1,
  TK_A2,
  TK_A3,
  TK_SATIR = 640
};
enum { TKM_SATIR = WM_APP + 1, TKM_BITTI, TKM_ILAN, TKM_ACIK, TKM_IS };
enum TakasGorunum { TG_ILANLAR, TG_TAKASLAR, TG_ISTEK, TG_ONAY, TG_ILANVER, TG_ILANIM, TG_KAPAT };
struct TakasPara {
  const char* ad;
  int hane;
};
static const TakasPara TAKAS_PARA[] = {{"NIM-test", 5}, {"XRP-test", 6}};
struct Tutar {
  long long n = 0;
  int hane = 8;
  std::string para;
};
struct TakasIlan {
  std::string id, sahip;
  int sira = 0;
  bool satar = false;
  Tutar jj, en, oteki;
  long long son = 0;
  bool benim = false;
};
struct TakasAcik {
  std::string id, durum;
  bool alir = false;
  Tutar jj, oteki;
  long long son = 0, donus = 0, donusIcinde = -1;
  bool kayip = false, kilitli = false, bitti = false;
  Tutar almaUcreti;
};
struct TakasSart {
  std::string adim, ozet, takas, kim, verYer, alYer, oder;
  Tutar ver, al, ucret, ucretEnCok, oteUcret; // ucret: the network fee, part of the terms: for locking the JJ exactly this one, for taking them later normally at most this one, and never more than ucretEnCok · oteUcret: of one transaction on the other chain
  long long son = 0, kilit = 0, otekiKilit = 0, acikOl = 0, cevap = 0;
  int para = -1;
  bool red = false;
}; // para: are the buyer's coins in place (1 yes, 0 no, -1 could not be seen)
struct TakasDurum {
  const char* kod;
  const wchar_t *ne, *jj, *oteki;
};
static const TakasDurum TAKAS_DURUM[] = {
    // {1}: the other coin. jj, oteki: state of that lock
    {"waiting-for-answer", L"İsteğin ilan sahibine gitti, cevabı bekleniyor. Hiçbir şey kilitli değil.", L"henüz yok", L"henüz yok"},
    {"asked", L"Satıcının cevabı bekleniyor. Bir şey kilitlemedin.", L"satıcı bekleniyor", L"henüz yok"},
    {"asked-late", L"İsteğin süresi doldu. Zamanında verilmiş bir cevap hâlâ gelebilir; gelmezse istek kendiliğinden kapanır.", L"satıcı bekleniyor",
     L"henüz yok"},
    {"declined", L"İlan sahibi isteği kabul etmedi. Bir şey kilitlemedin.", L"yok", L"yok"},
    {"lock-awaited", L"Satıcı cevap verdi. JJ kilidinin bir bloğa girmesi bekleniyor; bir şey ödemedin.", L"blok bekleniyor", L"henüz yok"},
    {"answered", L"JJ'ler senin için kilitlendi. Şartlara bakıp karar vermen bekleniyor.", L"kilitli", L"senin kararını bekliyor"},
    {"answer-refused", L"Satıcının cevabı anlaşılan şartlara uymuyor. Bir şey ödemedin, istek kendiliğinden kapanır.", L"şartlara uymuyor", L"yok"},
    {"answer-unseen", L"Satıcının cevabı şu an denetlenemiyor. Yeniden denenecek; bir şey ödemedin.", L"görülemedi", L"henüz yok"},
    {"locking-jj", L"JJ'lerin kilitleniyor, sonraki blok bekleniyor.", L"blok bekleniyor", L"henüz yok"},
    {"jj-locked", L"JJ'lerin kilitli. Karşı tarafın {1} kilitlemesi bekleniyor; gelmezse JJ'lerin kendiliğinden döner.", L"kilitli",
     L"karşı taraf bekleniyor"},
    {"other-lock-wrong", L"Karşı tarafın kilidi şartlara uymuyor, alınmadı. Düzelmezse JJ'lerin kendiliğinden döner.", L"kilitli",
     L"şartlara uymuyor"},
    {"taking-coins", L"{1} senin için kilitlendi ve şu an alınıyor. Masa açık kalsın.", L"karşı tarafa açılıyor", L"alınıyor"},
    {"coins-arriving", L"{1} geldi, kesinleşmesi bekleniyor.", L"karşı tarafa açıldı", L"geldi"},
    {"locking-coins", L"{1} tutarın kilitleniyor.", L"kilitli", L"kilitleniyor"},
    {"coins-locked", L"{1} tutarın kilitli, satıcının alması bekleniyor. Masa açık kalsın.", L"kilitli", L"kilitli"},
    {"coins-taken", L"Satıcı {1} tutarını aldı. JJ'leri açacak sır aranıyor. Masa açık kalsın.", L"kilitli", L"satıcı aldı"},
    {"coins-returning", L"Satıcı zamanında almadı. {1} tutarın sana geri dönüyor.", L"satıcıya dönecek", L"geri dönüyor"},
    {"taking-jj", L"Satıcı parasını aldı, JJ'lerin şu an alınıyor. Masa açık kalsın.", L"alınıyor", L"satıcı aldı"},
    {"jj-unseen", L"JJ kilidi açıldı ama düğümün bütün blokları göstermiyor. JJ'lerin nereye gittiği henüz görülemiyor. Masa açık kalsın.",
     L"görülemiyor", L""},
    {"leaked",
     L"JJ'lerin, bu program sırrı hiç göstermeden alındı: takasın dosyasını başkası okumuş. Karşı taraf {1} kilitlediyse alınıyor. Masa açık kalsın.",
     L"alındı", L"aranıyor"},
    {"trouble", L"Düğüm ya da öteki ağ bu turda cevap vermedi. Kendiliğinden yeniden denenecek.", L"görülemedi", L"görülemedi"},
    {"locked", L"Bu takas parolanı bekliyor: aşağıdan masayı aç.", L"", L""},
    {"complete", L"Takas tamamlandı.", L"", L""},
    {"returned", L"Takas olmadı. Kilitlediğin tutar geri döndü.", L"", L""},
    {"not-sent", L"Takas olmadı. Kilidin öteki ağa hiç ulaşmadı, {1} hâlâ adresinde.", L"", L""},
    {"over", L"İsteğin süresi doldu. Bir şey kilitlemedin.", L"", L""},
    {"coins-gone", L"{1} alınamadan karşı tarafa döndü. Karşı taraf JJ'lerini almazsa onlar da kendiliğinden döner.", L"", L""},
    {"jj-missed", L"JJ'ler zamanında alınamadı, satıcıya döndü.", L"", L""},
    {"jj-gone", L"JJ kilidi kapandı ve JJ'leri bu program almadı. Sen de almadıysan satıcıya döndü.", L"", L""},
    {"leaked-lost", L"JJ'lerin bu program sırrı göstermeden alındı, karşı taraf da bir şey kilitlemedi. Bu JJ'ler kayıp.", L"", L""},
};
static Panel takasPan;
static HWND takasPencere = nullptr, takasA[3] = {nullptr, nullptr, nullptr};
static TakasGorunum takasG = TG_ILANLAR;
static HANDLE takasYaz = nullptr;
static int takasNesil = 0, takasNo = 0, takasBekler = 0, takasBas = 0; // the desk is open while takasYaz is · takasBekler: number of the line whose answer is awaited
static bool takasHazir = false, takasIlanVar = false, takasIlanOkunuyor = false, takasSatar = true, takasCikis = false, takasSartIlk = false,
            takasRed = false;
static int takasParaNo = 0;
static std::atomic<bool> takasAcikMasa{false};
static std::atomic<int> takasSayi{0};
static std::vector<TakasIlan> takasIlan, takasBenim;
static std::vector<TakasAcik> takasAcik;
static std::vector<TakasSart> takasSoru;
static TakasIlan takasSecili;
static TakasSart takasSart;
static std::string takasSorun, takasSonDurum, takasBenAdres; // takasBenAdres: address of the account of takasYerim, once it is known
static std::wstring takasSoz, takasEk;
struct TakasYer { // a row on the screen: which offer, question or swap it is, not where that stood in its list. The lists can change while the rows stay (takasTazele)
  int tur;
  std::string id;
  float y;
};
static std::vector<TakasYer> takasYer;
static bool takasDevam = false; // tur: 0 offer · 1 question · 2 swap
static const std::string& takasKimlik(const TakasIlan& i) { return i.id; }
static const std::string& takasKimlik(const TakasAcik& t) { return t.id; }
static const std::string& takasKimlik(const TakasSart& s) { return s.ozet; }
template <class T>
static const T* takasSatiri(const std::vector<T>& l, const TakasYer& y) { // what the row shows, or nothing if it is not in the list any more
  for (const T& x : l)
    if (takasKimlik(x) == y.id) return &x;
  return nullptr;
}
static void takasKur(TakasGorunum g);
static void kapat();

// ---- reading: known forms only
static long long tamSayi(const std::string& o, const char* a, long long yok = 0) {
  const std::string s = jsonAlan(o, 0, a);
  size_t i = s.size() && s[0] == '-';
  if (s.size() == i || s.size() > 18) return yok;
  for (; i < s.size(); i++)
    if (!isdigit((unsigned char)s[i])) return yok;
  return atoll(s.c_str());
}
static bool jsonEvet(const std::string& o, const char* a) { return jsonAlan(o, 0, a) == "true"; }
static bool takasTutar(const std::string& o, const char* a, Tutar& t) {
  const std::string h = jsonAlan(o, 0, a);
  if (h.empty() || h[0] != '{') return false;
  t.n = tamSayi(h, "units", -1);
  t.hane = (int)tamSayi(h, "places", -1);
  t.para = harfRakam(h, "coin");
  if (t.n <= 0) return false;
  if (t.para == "JJ") return t.hane == 8;
  for (const TakasPara& p : TAKAS_PARA)
    if (t.para == p.ad) return t.hane == p.hane;
  return false;
}
static std::wstring tutarYaz(const Tutar& t, bool para = true) {
  long long k = 1;
  for (int i = 0; i < t.hane; i++) k *= 10;
  char b[64];
  snprintf(b, 64, "%lld%c%0*lld", t.n / k, ondalik(), t.hane, t.n % k);
  std::string s = b;
  while (s.back() == '0') s.pop_back();
  if (!isdigit((unsigned char)s.back())) s.pop_back();
  return genis(para ? s + " " + t.para : s);
}
static long long tutarOku(const std::string& y, int hane) {
  long long n = miktarOku(y);
  for (int i = hane; i < 8; i++) {
    if (n < 0 || n % 10) return -1;
    n /= 10;
  }
  return n > 0 ? n : -1;
} // miktarOku reads 8 decimals
static std::string tutarSade(long long n, int hane) {
  long long k = 1;
  for (int i = 0; i < hane; i++) k *= 10;
  char b[64];
  snprintf(b, 64, "%lld.%0*lld", n / k, hane, n % k);
  return b;
}
static std::wstring takasSaat(long long ms) {
  time_t z = (time_t)(ms / 1000);
  tm t{};
  if (ms <= 0 || localtime_s(&t, &z)) return L"?";
  wchar_t b[40];
  swprintf(b, 40, L"%02d.%02d %02d:%02d", t.tm_mday, t.tm_mon + 1, t.tm_hour, t.tm_min);
  return b;
}
static std::wstring takasSure(long long ms) {
  const long long d = std::max(0LL, ms / 60000);
  std::wstring s;
  if (d >= 60) s = std::to_wstring(d / 60) + D(L" saat");
  if (d % 60 || d < 60) s += (s.empty() ? L"" : L" ") + std::to_wstring(d % 60) + D(L" dakika");
  return s;
}
static std::wstring yerKoy(std::wstring s, const std::wstring& v) {
  for (size_t i; (i = s.find(L"{1}")) != std::wstring::npos;) s.replace(i, 3, v);
  return s;
}
static const TakasDurum* takasDurumu(const std::string& k) {
  for (const TakasDurum& d : TAKAS_DURUM)
    if (k == d.kod) return &d;
  return nullptr;
}
static bool ilanOku(const std::string& o, TakasIlan& i) {
  i.id = harfRakam(o, "id");
  i.sahip = harfRakam(o, "maker");
  i.sira = (int)tamSayi(o, "slot", -1);
  i.satar = jsonEvet(o, "sellsJJ");
  i.son = tamSayi(o, "until");
  return i.id.size() == 64 && jj1Dogru(i.sahip) && i.sira >= 0 && takasTutar(o, "jj", i.jj) && takasTutar(o, "least", i.en) &&
         takasTutar(o, "other", i.oteki) && i.oteki.para != "JJ";
}
static bool takasOku(const std::string& o, TakasAcik& t, bool bitti) {
  t.id = harfRakam(o, "id");
  t.durum = harfRakam(o, "state");
  t.alir = jsonEvet(o, "buysJJ");
  t.son = tamSayi(o, "until");
  t.bitti = bitti;
  const std::string d = jsonAlan(o, 0, "onAgain");
  if (!d.empty() && d[0] == '{') {
    t.kilitli = true;
    t.donus = tamSayi(d, "by");
    t.donusIcinde = tamSayi(d, "withinMs", -1);
    t.kayip = jsonEvet(d, "elseLost");
  }
  takasTutar(o, "claimFee", t.almaUcreti); // only there when it is more than was agreed to
  return takasTutar(o, "jj", t.jj) && takasTutar(o, "other", t.oteki);
}
static bool sartOku(const std::string& o, TakasSart& s) {
  s.adim = harfRakam(o, "step");
  s.ozet = harfRakam(o, "terms");
  s.takas = harfRakam(o, "swap");
  s.kim = harfRakam(o, "with");
  s.verYer = harfRakam(o, "giveTo");
  s.alYer = harfRakam(o, "getAt");
  s.oder = harfRakam(o, "paysFrom");
  s.son = tamSayi(o, "until");
  s.kilit = tamSayi(o, "lockedForMs");
  s.otekiKilit = tamSayi(o, "otherLockedForMs");
  s.acikOl = tamSayi(o, "mustBeOnWithinMs");
  s.cevap = tamSayi(o, "answerWithinMs");
  s.red = jsonEvet(o, "mayDecline");
  {
    const std::string p = jsonAlan(o, 0, "coinsThere");
    s.para = p == "true" ? 1 : p == "false" ? 0 : -1;
  }
  if (const char* alan = s.adim == "lock-jj" ? "fee" : s.adim == "lock-coins" ? "claimFeeUpTo" : nullptr) {
    if ((!takasTutar(o, alan, s.ucret) && s.ucret.n != 0) || s.ucret.para != "JJ" || s.ucret.hane != 8) return false; // nothing is a fee too
    if (s.adim == "lock-coins" && (!takasTutar(o, "claimFeeAtMost", s.ucretEnCok) || s.ucretEnCok.para != "JJ" || s.ucretEnCok.n < s.ucret.n)) return false;
    const std::string u = jsonAlan(o, 0, "otherFeeEach"); // null: a transaction there costs nothing
    if (u.empty() || (u != "null" && !takasTutar(o, "otherFeeEach", s.oteUcret))) return false;
    if (s.kilit <= 0 || (s.adim == "lock-jj" && s.otekiKilit <= 0)) return false; // both times are part of what is agreed to
  }
  const bool yer = s.adim == "lock-coins" ? !s.verYer.empty()
                   : s.adim == "lock-jj"  ? !s.alYer.empty() && !s.oder.empty()
                                          : s.adim == "take-offer" || s.adim == "ask-seller";
  return yer && s.ozet.size() == 64 && jj1Dogru(s.kim) && s.son > 0 && takasTutar(o, "give", s.ver) && takasTutar(o, "get", s.al) &&
         (s.ver.para == "JJ") != (s.al.para == "JJ");
}
static bool takasAgi(const KasaYeri& y) { return y.belli && y.deneme; } // test networks only
static const wchar_t* takasYok(const KasaYeri& y) { return y.belli ? D(L"Takas şimdilik yalnız deneme ağlarında açık.") : D(L"Düğüme ulaşılamadı. JJ ağı bu bilgisayarda çalışıyor mu?"); }
// Where the desk works: network, account, keystore, node. The window is drawn with this place, and whatever a press starts is started there. It changes in one function
// only (takasYereGec), and with it goes everything that was shown or typed for the old one. It is behind the picture's choice until the timer or a press looks (takasYerEski)
static KasaYeri takasYerim;
static int takasYerNo = 0; // counts the places: what was read for an earlier one is not shown
static bool takasYerEski() { return !takasYaz && !takasBekler && !(simdikiKasa() == takasYerim); } // an open desk and a command that runs keep their place
static const wchar_t* takasRet(const std::string& k) {
  if (k == "changed") return D(L"Şartlar bu arada değişti. Hiçbir şey yapılmadı; yeni haline bak.");
  if (k == "amount") return D(L"Tutar şartlardaki tutar değil. Hiçbir şey yapılmadı.");
  if (k == "not-ready") return D(L"Öteki ağ cevap vermiyor ya da oradaki adresinde yeterli para yok. Hiçbir şey yapılmadı.");
  if (k == "failed") return D(L"Bu adım yapılamadı. Neyin açık olduğu Takaslarım'da yazar.");
  return D(L"Cüzdan programı bu isteği anlamadı. Hiçbir şey yapılmadı.");
}

// ---- texts for the window from other threads: the message carries only a number. Another program can send this window messages, but no address that we would then read
static std::mutex takasPostaKilit;
static std::map<LPARAM, std::string> takasPostasi;
static LPARAM takasPostaNo(const std::string& s) {
  static LPARAM no = 0;
  std::lock_guard<std::mutex> k(takasPostaKilit);
  takasPostasi[++no] = s;
  return no;
}
static bool takasPostaAl(LPARAM no, std::string& s) {
  std::lock_guard<std::mutex> k(takasPostaKilit);
  auto i = takasPostasi.find(no);
  if (i == takasPostasi.end()) return false;
  s = std::move(i->second);
  takasPostasi.erase(i);
  return true;
}
static void takasPosta(HWND p, UINT m, WPARAM w, const std::string& s) {
  const LPARAM no = takasPostaNo(s);
  std::string bos;
  if (!PostMessageW(p, m, w, no)) takasPostaAl(no, bos);
}
// ---- the desk: the process of swap-room. Only we hold the writing end of the pipe (no child inherits it): however the picture ends, the pipe closes and the desk ends by itself
static bool takasSurec(const std::string& girdi) {
  HANDLE u[6] = {};
  auto kapa = [&] {
    for (HANDLE& h : u)
      if (h) {
        CloseHandle(h);
        h = nullptr;
      }
  };
  if (!CreatePipe(&u[0], &u[1], nullptr, (DWORD)girdi.size() + 4096) || !CreatePipe(&u[2], &u[3], nullptr, 0) || !CreatePipe(&u[4], &u[5], nullptr, 0)) {
    kapa();
    return false;
  }
  PROCESS_INFORMATION pi{};
  const bool oldu = surecAc(jjnetKomutu(), true, u[0], u[3], u[5], 0, pi);
  for (int i : {0, 3, 5}) {
    CloseHandle(u[i]);
    u[i] = nullptr;
  }
  if (!oldu) {
    kapa();
    return false;
  }
  CloseHandle(pi.hThread);
  DWORD y = 0;
  if (!WriteFile(u[1], girdi.data(), (DWORD)girdi.size(), &y, nullptr) || y != girdi.size()) {
    kapa();
    CloseHandle(pi.hProcess);
    return false;
  }
  takasYaz = u[1];
  const int nesil = ++takasNesil;
  const HWND p = takasPencere;
  const HANDLE cikti = u[2], hata = u[4], surec = pi.hProcess;
  isci("takas masasi", [=] {
    std::string son, bir;
    std::thread h([&] {
      korumali("takas masasi", [&] {
        char t[1024];
        DWORD n;
        while (ReadFile(hata, t, sizeof t, &n, nullptr) && n)
          if (son.size() < 65536) son.append(t, n);
      });
    });
    korumali("takas masasi", [&] {
      char t[4096];
      DWORD n;
      while (ReadFile(cikti, t, sizeof t, &n, nullptr) && n)
        for (DWORD i = 0; i < n; i++)
          if (t[i] == '\n') {
            takasPosta(p, TKM_SATIR, nesil, bir);
            bir.clear();
          } else if (bir.size() < (1 << 22)) bir += t[i];
    });
    h.join();
    CloseHandle(cikti);
    CloseHandle(hata);
    WaitForSingleObject(surec, 10000);
    DWORD kod = 0;
    GetExitCodeProcess(surec, &kod);
    cikisYaz("swap-room", kod);
    CloseHandle(surec);
    takasPosta(p, TKM_BITTI, nesil, son);
  });
  return true;
}
static void takasKapat() {
  if (takasYaz) {
    CloseHandle(takasYaz);
    kayit("takas masasi kapandi");
  }
  takasYaz = nullptr;
  takasNesil++;
  takasHazir = false;
  takasBekler = 0;
  takasAcikMasa = false;
  takasSayi = 0;
  takasSoru.clear();
  takasBenim.clear();
  takasSonDurum.clear();
  takasSorun.clear();
}
static bool takasSoyle(const std::string& govde) { // govde: the object {"do":...} without its closing bracket
  if (!takasYaz || takasBekler) return false;
  const std::string s = govde + ",\"nr\":" + std::to_string(++takasNo) + "}\n";
  DWORD n = 0;
  if (!WriteFile(takasYaz, s.data(), (DWORD)s.size(), &n, nullptr) || n != s.size()) return false;
  takasBekler = takasNo;
  return true;
}
static int takasSuren() {
  int n = 0;
  for (const TakasAcik& t : takasAcik)
    if (!t.bitti && t.kilitli) n++;
  return n;
}
static void takasOkuCalis(std::vector<std::string> kalan, UINT ileti) { // reading without the password: offers, open swaps
  std::string g = cuzdanGirdi(kalan, "", ",\"data\":\"1\"" + dar(takasEk), takasYerim);
  Silen gSil(g);
  const HWND p = takasPencere;
  const int yer = takasYerNo;
  // whose offers are "yours": the address is read here too, for the same place, and comes in the line before the list. The window itself never waits for it: while it waited, another place could come
  std::string ben = takasBenAdres;
  const std::string sor = ileti == TKM_ILAN && ben.empty() && !kasasiYok(takasYerim) ? cuzdanGirdi({"address", std::to_string(takasYerim.hesap)}, "", "", takasYerim) : "";
  isci("takas", [=]() mutable {
    DWORD kod;
    if (!sor.empty()) {
      ben = calistirIs(jjnetKomutu(), sor, kod);
      while (!ben.empty() && isspace((unsigned char)ben.back())) ben.pop_back();
      if (kod || !jj1Dogru(ben)) ben.clear();
    }
    const std::string c = calistirIs(jjnetKomutu(), g, kod);
    const size_t i = c.find(ileti == TKM_ILAN ? "{\"type\":\"offers\"" : "{\"type\":\"open\"");
    const std::string s = i == std::string::npos ? "" : c.substr(i, jsonAtla(c, i) - i);
    takasPosta(p, ileti, yer, !kod && jsonDogru(s) ? (ileti == TKM_ILAN ? ben + "\n" : "") + s : "");
  });
}
static void takasYereGec(bool soyle) { // soyle: say it even if nothing was typed
  bool yarim = soyle || (takasG != TG_ILANLAR && takasG != TG_TAKASLAR);
  for (HWND a : takasA)
    if (a && GetWindowTextLengthW(a)) {
      yarim = true;
      SetWindowTextW(a, L"");
    }
  takasYerim = simdikiKasa();
  takasYerNo++;
  takasIlan.clear();
  takasBenim.clear();
  takasBenAdres.clear();
  takasAcik.clear();
  takasSecili = TakasIlan();
  takasIlanVar = takasIlanOkunuyor = false;
  takasSoz = yarim ? D(L"Bu sırada ağ ya da hesap değişti. Üstteki yeni haline bak, sonra yeniden dene.") : L"";
  takasKur(TG_ILANLAR);
}
static void takasOkut() { // the lists of the place on the screen
  if (!takasPencere || !agVar || !takasAgi(takasYerim) || takasYerim.yol.empty()) return;
  if (!takasIlanOkunuyor) {
    takasIlanOkunuyor = true;
    takasOkuCalis({"offers"}, TKM_ILAN);
  }
  if (!takasYaz && !kasasiYok(takasYerim)) takasOkuCalis({"swaps"}, TKM_ACIK);
}
static void takasYenile() {
  if (!takasPencere) return;
  if (takasYerEski()) takasYereGec(false);
  takasOkut();
}
// notice from the icon next to the clock: when a decision is awaited or a swap has ended while the window is hidden
static void takasHaber(const char* ne, const std::wstring& y, int kutu = HB_TAKAS) { // taken back when the desk is opened (takasAc)
  kayit("takas haberi: %s", ne); // no amounts in the log
  haberVer(-1, L"JJ", y, kutu);
}
static bool takasOnde() { return takasPencere && IsWindowVisible(takasPencere); }

// ---- drawing
static std::wstring takasAnlat(const TakasAcik& t) {
  const TakasDurum* d = takasDurumu(t.durum);
  const std::wstring pahali = t.almaUcreti.para == "JJ" && t.almaUcreti.n > 0 ? L" " + yerKoy(D(L"Ağın ücreti yükseldi: JJ'leri almak {1} tutuyor, onayladığından fazla."), tutarYaz(t.almaUcreti)) : L"";
  return d ? yerKoy(D(d->ne), genis(t.oteki.para)) + pahali : std::wstring(D(L"Bu takasın durumunu programın bu sürümü tanımıyor."));
}
static std::wstring takasDonus(const TakasAcik& t) { // until when the desk has to be open again if it is closed now
  if (!t.kilitli) return L"";
  std::wstring z = t.donusIcinde == 0  ? std::wstring(D(L"Masayı şimdi kapatma"))
                   : t.donusIcinde > 0 ? yerKoy(D(L"Masayı kapatırsan {1} içinde yeniden aç"), takasSure(t.donusIcinde))
                                       : yerKoy(D(L"Masayı kapatırsan {1} olmadan yeniden aç"), takasSaat(t.donus));
  return z + (t.kayip ? D(L"; yoksa bu takastaki paranı kaybedebilirsin.") : D(L"; yoksa takas olmaz, JJ'lerin kendiliğinden döner."));
}
static std::wstring ilanYazi(const TakasIlan& i) {
  std::wstring m = tutarYaz(i.jj, false);
  if (i.en.n != i.jj.n) m = tutarYaz(i.en, false) + L" – " + m;
  return yerKoy(i.benim   ? i.satar ? D(L"Senin ilanın: {1} JJ satıyorsun") : D(L"Senin ilanın: {1} JJ istiyorsun")
                  : i.satar ? D(L"JJ al: {1} JJ")
                          : D(L"JJ sat: {1} JJ"),
                m) +
         L"  ·  " + tutarYaz(i.oteki);
}
static std::wstring soruYazi(const TakasSart& s) { return yerKoy(D(L"Kararını bekliyor: {1}"), tutarYaz(s.ver) + L" \u2192 " + tutarYaz(s.al)); }
static std::wstring takasSoruHaberi() { return D(L"Bir takas kararını bekliyor."); }
// A swap is open and the desk is not. What is at stake: 0 it only does not go on · 1 money, but there is time · 2 money, within three hours · 3 money, now: the secret has been shown, or the hour has passed.
// That hour lies one before the first moment at which the lock on the JJ can end (swap_run.rs, back). Three hours after it, opening at once saves nothing any more; what is left then waits for its owner
static const long long TAKAS_SON = 3 * 3600000LL;
static int takasOnem(const TakasAcik& t, long long simdi) {
  if (!t.kayip || (t.donus > 0 && simdi - t.donus >= TAKAS_SON)) return 0;
  if (t.donus <= simdi) return 3;
  return t.donus - simdi < 3 * 3600000LL ? 2 : 1;
}
static std::wstring takasAcikHaberi(const TakasAcik& t, long long simdi) {
  const int o = takasOnem(t, simdi);
  return o == 3   ? std::wstring(D(L"Takas masası hemen açılmazsa paranı kaybedebilirsin."))
         : o > 0 ? yerKoy(D(L"Takas masası {1} olmadan açılmazsa paranı kaybedebilirsin."), takasSaat(t.donus))
                 : std::wstring(D(L"Takas masası kapalı olduğu için açık takasın ilerlemiyor."));
}
struct TakasDendi {
  int onem = -1;                // what was said about this swap, or less if less is at stake by now
  unsigned long long an = 0, ilk = 0; // when, and when it was first said that it is now. Of the clock that no date moves
};
static const unsigned long long TAKAS_YINE = 30 * 60000ULL; // money, now: said again so often while the desk is closed
// Which swap is to be spoken of now, the most urgent first; -1: none. Each swap has its own: another one that is said, or was said before, takes nothing from it.
// simdi: the date, for the hours of the swaps · an: GetTickCount64
static int takasUyar(const std::vector<TakasAcik>& l, long long simdi, unsigned long long an, std::map<std::string, TakasDendi>& dendi) {
  for (auto d = dendi.begin(); d != dendi.end();) d = std::any_of(l.begin(), l.end(), [&](const TakasAcik& t) { return t.id == d->first; }) ? std::next(d) : dendi.erase(d);
  auto onem = [&](const TakasAcik& t) { // the secret has been shown: no hour is known, but the lock on the coins is shorter than this (deal.rs, OTHER_LOCK_MS)
    const TakasDendi& d = dendi[t.id];
    const int o = takasOnem(t, simdi);
    return o == 3 && t.donus <= 0 && d.ilk && an - (d.ilk - 1) >= (unsigned long long)TAKAS_SON ? 0 : o;
  };
  int en = -1;
  for (int i = 0; i < (int)l.size(); i++) {
    TakasDendi& d = dendi[l[i].id];
    const int o = onem(l[i]);
    if (o < d.onem) d.onem = o; // the date was put right, or it is over: what comes later is said again
    if (d.onem >= 0 && !(o >= 2 && o > d.onem) && !(o == 3 && an - d.an >= TAKAS_YINE)) continue;
    const int e = en < 0 ? -1 : onem(l[en]);
    if (o > e || (o == e && o && l[i].donus < l[en].donus)) en = i;
  }
  if (en < 0) return -1;
  const int o = onem(l[en]);
  for (const TakasAcik& t : l)
    if (t.id == l[en].id || ((o == 0 || o == 3) && onem(t) == o)) { // the same sentence says it for all of them
      TakasDendi& d = dendi[t.id];
      d.onem = o;
      d.an = an;
      if (o == 3 && !d.ilk) d.ilk = an + 1; // 0: not yet
    }
  return en;
}
static void takasCizim(Panel& P, Gdiplus::Graphics& g) {
  Gdiplus::FontFamily aile(L"Segoe UI"), hafif(L"Segoe UI Light"), sabitYazi(L"Consolas");
  auto F = [&](float v) { return (float)pw(P, v); };
  Gdiplus::SolidBrush beyaz(Gdiplus::Color(255, 255, 255, 255)), soluk(Gdiplus::Color(212, 255, 255, 255));
  Gdiplus::StringFormat sf, tek;
  tek.SetFormatFlags(Gdiplus::StringFormatFlagsNoWrap);
  tek.SetTrimming(Gdiplus::StringTrimmingEllipsisCharacter);
  Gdiplus::Font fM(&aile, (float)pyazi(P, 16), Gdiplus::FontStyleRegular, Gdiplus::UnitPixel),
      fK(&aile, (float)pyazi(P, 14), Gdiplus::FontStyleRegular, Gdiplus::UnitPixel), fB(&hafif, F(34), Gdiplus::FontStyleRegular, Gdiplus::UnitPixel),
      fO(&hafif, F(23), Gdiplus::FontStyleRegular, Gdiplus::UnitPixel), fA(&sabitYazi, F(16.5f), Gdiplus::FontStyleRegular, Gdiplus::UnitPixel);
  auto yaz = [&](const std::wstring& s, const Gdiplus::Font& f, float x, float y, float en, float boy, bool sol = false, bool sar = true) {
    g.DrawString(s.c_str(), -1, &f, Gdiplus::RectF(F(x), F(y), F(en), F(boy)), sar ? &sf : &tek, sol ? &soluk : &beyaz);
  };
  const wchar_t* bas = takasG == TG_ONAY      ? takasSart.adim == "take-offer"   ? D(L"İsteğini gönder")
                                                : takasSart.adim == "ask-seller" ? D(L"İlanına istek geldi")
                                                                                 : D(L"Kilitlemeden önce son kontrol")
                            : takasG == TG_ISTEK ? D(L"Bu ilandan ne kadar?")
                       : takasG == TG_ILANVER ? D(L"Yeni ilan")
                       : takasG == TG_ILANIM  ? D(L"Senin ilanın")
                       : takasG == TG_KAPAT   ? D(L"Açık takasın var")
                                              : D(L"Takas masası");
  panelBaslik(P, g, D(L"CÜZDAN · TAKAS"), bas);
  yaz(agYazi(takasYerim) + L" · " + hesapAdi(takasYerim.hesap) + L" · " +
          (takasYaz ? takasHazir ? D(L"masa açık") : D(L"masa açılıyor…") : D(L"masa kapalı")),
      fK, 54, 138, 780, 24, true, false);
  if (takasG == TG_ILANLAR || takasG == TG_TAKASLAR) {
    {
      const float* c = R4[P.renk];
      Gdiplus::Pen k(
          Gdiplus::Color(255, (BYTE)(c[0] + (255 - c[0]) * 0.55f), (BYTE)(c[1] + (255 - c[1]) * 0.55f), (BYTE)(c[2] + (255 - c[2]) * 0.55f)),
          std::max(1.f, 2.f * P.s));
      const float x = takasG == TG_ILANLAR ? 56.f : 214.f;
      g.DrawLine(&k, F(x + 10), F(216), F(x + 140), F(216));
    }
    if (takasG == TG_ILANLAR && takasYer.empty())
      yaz(!takasAgi(takasYerim) ? takasYok(takasYerim)
          : takasIlanVar ? D(L"Şu an ilan yok. İstersen ilk ilanı sen ver.")
                         : D(L"İlanlar okunuyor…"),
          fM, 56, 244, 780, 60, true);
    if (takasG == TG_TAKASLAR && takasYer.empty()) yaz(D(L"Açık takasın yok."), fM, 56, 244, 780, 60, true);
    for (const TakasYer& y : takasYer)
      if (const TakasAcik* satir = y.tur == 2 ? takasSatiri(takasAcik, y) : nullptr) {
        const TakasAcik& t = *satir;
        const TakasDurum* d = takasDurumu(t.durum);
        const std::wstring pa = genis(t.oteki.para);
        yaz(yerKoy(t.alir ? D(L"{1} alıyorsun") : D(L"{1} veriyorsun"), tutarYaz(t.jj)) + L"   ·   " +
                yerKoy(t.alir ? D(L"{1} veriyorsun") : D(L"{1} alıyorsun"), tutarYaz(t.oteki)),
            fO, 53, y.y, 790, 34, false, false);
        yaz(takasAnlat(t), fM, 55, y.y + 34, 780, 46);
        std::wstring k;
        if (!t.bitti && d && *d->jj) k = std::wstring(D(L"JJ kilidi: ")) + D(d->jj);
        if (!t.bitti && d && *d->oteki) k += (k.empty() ? L"" : L"   ·   ") + pa + D(L" kilidi: ") + D(d->oteki);
        if (t.kilitli && t.son > 0 && !t.bitti)
          k += (k.empty() ? L"" : L"   ·   ") +
               yerKoy(t.alir ? D(L"satıcı almazsa {1} sonrası geri alınır") : D(L"olmazsa JJ'lerin {1} sonrası döner"), takasSaat(t.son));
        yaz(k, fK, 55, y.y + 80, 790, 22, true, false);
        if (!t.bitti) yaz(takasDonus(t), fK, 55, y.y + 101, 790, 22, true, false);
        Gdiplus::Pen c(Gdiplus::Color(46, 255, 255, 255), 1.f);
        const float alt = y.y + (t.bitti ? 74 : 132);
        g.DrawLine(&c, F(56), F(alt), F(844), F(alt));
      }
  } else if (takasG == TG_ISTEK) {
    const TakasIlan& i = takasSecili;
    yaz(ilanYazi(i), fB, 51, 186, 800, 50, false, false);
    yaz(D(L"İLAN SAHİBİ"), fK, 55, 250, 300, 22, true);
    yaz(genis(i.sahip), fA, 55, 272, 800, 26, false, false);
    yaz(i.satar
            ? D(L"Sen öteki parayı verirsin, JJ alırsın. Önce ilan sahibi JJ'lerini senin için kilitler; sen ancak ondan sonra, yeniden sorulunca kilitlersin.")
            : D(L"Sen JJ verirsin, öteki parayı alırsın. Kilitlemeden önce sana bütün şartlar yeniden gösterilir ve sorulur."),
        fM, 55, 316, 780, 70, true);
    yaz(yerKoy(D(L"Kaç JJ? ({1} arası)"), tutarYaz(i.en, false) + L" – " + tutarYaz(i.jj, false)), fK, 55, 410, 700, 22, true);
    panelGirdiKutu(P, g, 56, 420, 434);
  } else if (takasG == TG_ONAY) {
    const TakasSart& s = takasSart;
    yaz(s.adim == "lock-jj" ? D(L"VERİYORSUN") + (L"   \u00B7   " + yerKoy(D(L"ayrıca {1} ağ ücreti"), tutarYaz(s.ucret))) : std::wstring(D(L"VERİYORSUN")), fK, 55, 182,
        390, 22, true);
    yaz(tutarYaz(s.ver), fB, 51, 202, 390, 48, false, false);
    yaz(s.adim == "lock-coins" ? D(L"ALIYORSUN") + (L"   \u00B7   " + yerKoy(D(L"alma ücreti olağan en çok {1}"), tutarYaz(s.ucret))) : std::wstring(D(L"ALIYORSUN")), fK, 455, 182,
        390, 22, true);
    yaz(tutarYaz(s.al), fB, 451, 202, 390, 48, false, false);
    float y = 262;
    auto adres = [&](const wchar_t* e, const std::string& a) {
      yaz(e, fK, 55, y, 780, 22, true);
      yaz(genis(a), fA, 55, y + 21, 800, 26, false, false);
      y += 54;
    };
    adres(D(L"KİMİNLE"), s.kim);
    if (!s.verYer.empty()) adres(D(L"PARANIN KİLİTLENDİĞİ ALICI"), s.verYer);
    if (!s.oder.empty()) adres(D(L"KARŞI TARAF BU ADRESTEN KİLİTLER"), s.oder);
    if (!s.alYer.empty()) adres(D(L"SANA GELECEĞİ ADRES"), s.alYer);
    std::wstring a;
    const std::wstring kl = takasSure(s.kilit);
    if (s.adim == "take-offer")
      a = std::wstring(D(L"Bu adım hiçbir şeyi kilitlemez ve seni bağlamaz. İstek ilan sahibine gider; cevap için süresi: ")) + takasSure(s.cevap) +
          D(L". Kilitlemeden önce sana yeniden sorulur.");
    else if (s.adim == "ask-seller")
      a = D(
          L"İlanındaki JJ'leri satmak isteyen biri var. Evet dersen ondan JJ'lerini kilitlemesi istenir. Sen henüz bir şey kilitlemezsin; ödemeden önce yeniden sorulur.");
    else if (s.adim == "lock-jj") {
      if (s.ucret.n > 1000000) a = D(L"DİKKAT: ağ ücreti alışılandan çok yüksek ve geri gelmez. ");
      a += yerKoy(
          D(L"JJ'lerin {1} kilitlenir. Karşı taraf kendi parasını kilitleyince masa onu alır. Kilitlemezse JJ'lerin süre dolunca kendiliğinden döner; o zamana kadar kullanılamaz."),
          kl);
      a += L" " + yerKoy(D(L"Karşı taraf parasını {1} kilitler."), takasSure(s.otekiKilit)) + L" ";
      a += s.para == 1   ? D(L"Karşı tarafın parası şu an adresinde duruyor.")
           : s.para == 0 ? D(L"DİKKAT: karşı tarafın adresinde şu an bu para yok.")
                         : D(L"Karşı tarafın parasının yerinde olup olmadığı şu an görülemiyor.");
    } else
      a = yerKoy(D(L"Paran {1} kilitlenir. Satıcı almazsa geri alınır. Satıcı alırsa JJ'lerini bu masa alır: "), kl) +
          yerKoy(D(L"bundan sonra en geç {1} içinde masa yeniden açık olmalı, yoksa JJ'leri alamazsın."), takasSure(s.acikOl));
    if (s.adim == "lock-coins")
      a += L" " + yerKoy(D(L"JJ'leri alırken ağ ücreti olağan en çok {1} tutar."), tutarYaz(s.ucret)) + L" " +
           yerKoy(D(L"Ağın ücreti o zamana kadar yükselirse daha fazla öder, ama en çok {1}: alacağının yarısı."), tutarYaz(s.ucretEnCok));
    if (!s.oteUcret.para.empty()) a += L" " + yerKoy(D(L"Öteki ağdaki her işlem ayrıca en çok {1} tutar."), tutarYaz(s.oteUcret));
    yaz(a, fM, 55, y + 4, 785, 556 - y, true);
    yaz(yerKoy(D(L"Bu şartlar en geç {1} tarihine kadar geçerli."), takasSaat(s.son)), fK, 55, 566, 780, 22, true);
    yaz(yerKoy(D(L"Onaylamak için vereceğin tutarı yaz ({1})"), genis(s.ver.para)), fK, 55, 604, 700, 22, true);
    panelGirdiKutu(P, g, 56, 420, 628);
  } else if (takasG == TG_ILANVER) {
    yaz(D(L"İlan kimseyi bağlamaz ve bir şey kilitlemez. Biri kabul edince sana sorulur; bunun için masa açık olmalı. İlan 24 saat durur."), fM, 55,
        182, 785, 50, true);
    yaz(takasSatar ? D(L"Satacağın JJ") : D(L"Almak istediğin JJ"), fK, 55, 318, 360, 22, true);
    panelGirdiKutu(P, g, 56, 420, 342);
    yaz((takasSatar ? D(L"Hepsine karşılık istediğin tutar: ") : D(L"Hepsine karşılık vereceğin tutar: ")) + genis(TAKAS_PARA[takasParaNo].ad), fK,
        455, 318, 390, 22, true);
    panelGirdiKutu(P, g, 456, 844, 342);
    yaz(D(L"Kasa parolan"), fK, 55, 410, 360, 22, true);
    panelGirdiKutu(P, g, 56, 420, 434);
  } else if (takasG == TG_ILANIM) {
    yaz(ilanYazi(takasSecili), fO, 53, 190, 790, 40, false, false);
    yaz(yerKoy(D(L"{1} tarihine kadar tahtada durur. Geri alırsan tahtadan kalkar; süren bir takası etkilemez."), takasSaat(takasSecili.son)), fM, 55,
        236, 785, 50, true);
    yaz(D(L"Kasa parolan"), fK, 55, 410, 360, 22, true);
    panelGirdiKutu(P, g, 56, 420, 434);
  } else if (takasG == TG_KAPAT) {
    yaz(D(L"Takasın kilitli bir adımda. Masa açık kalırsa program gerekeni kendi yapar; pencereyi gizlemen onu durdurmaz."), fM, 55, 182, 785, 50,
        true);
    float y = 246;
    int n = 0;
    for (const TakasAcik& t : takasAcik)
      if (!t.bitti && t.kilitli) {
        if (n++ == 4) break;
        yaz(tutarYaz(t.jj) + L"  ·  " + tutarYaz(t.oteki), fO, 53, y, 790, 34, false, false);
        yaz(takasDonus(t), fM, 55, y + 34, 785, 46);
        y += 90;
      }
    if (takasSuren() > 4) yaz(yerKoy(D(L"ve {1} takas daha"), std::to_wstring(takasSuren() - 4)), fK, 55, 610, 400, 22, true);
  }
  std::wstring d = takasSoz;
  if (d.empty() && takasYaz && !takasSorun.empty())
    d = takasSorun == "node" ? D(L"JJ düğümün şu an cevap vermiyor. Kendiliğinden yeniden denenecek.")
                             : D(L"Bu tur tamamlanamadı. Kendiliğinden yeniden denenecek.");
  if ((takasG == TG_ILANLAR || takasG == TG_TAKASLAR) && !takasYaz) {
    yaz(D(L"Kasa parolan (masa açılırken bir kez sorulur, saklanmaz)"), fK, 55, 634, 600, 22, true);
    panelGirdiKutu(P, g, 56, 420, 658);
  }
  if (!d.empty()) {
    const bool liste = takasG == TG_ILANLAR || takasG == TG_TAKASLAR;
    if (liste && takasYaz) yaz(d, fM, 55, 650, 785, 56);
    else if (takasG == TG_ONAY || liste) yaz(d, fK, 455, takasG == TG_ONAY ? 628.f : 642.f, 392, 64);
    else yaz(d, fM, 55, 510, 785, 60);
  }
}

// ---- the views: each has only its own buttons and fields
static void takasKaynak(std::vector<TakasYer>& l) { // the list: everything, placed after scrolling
  if (takasG == TG_ILANLAR)
    for (const TakasIlan& i : takasIlan) l.push_back({0, i.id, 44});
  else if (takasG == TG_TAKASLAR) {
    for (const TakasSart& s : takasSoru) l.push_back({1, s.ozet, 48});
    for (const TakasAcik& t : takasAcik) l.push_back({2, t.id, t.bitti ? 84.f : 142.f});
  }
}
static void takasListe() {
  std::vector<TakasYer> l;
  takasKaynak(l);
  takasBas = std::clamp(takasBas, 0, std::max(0, (int)l.size() - 1));
  takasYer.clear();
  float y = 236;
  size_t i = takasBas;
  for (; i < l.size() && y + l[i].y <= 588; i++) {
    takasYer.push_back({l[i].tur, l[i].id, y});
    y += l[i].y;
  }
  takasDevam = i < l.size();
}
static bool takasTutuyor() { return takasG == TG_ONAY && takasA[0] && tutarOku(alanOku(takasA[0]), takasSart.ver.hane) == takasSart.ver.n; }
static void takasKur(TakasGorunum yeni) {
  if (!takasPencere) return;
  Panel& P = takasPan;
  if (yeni != takasG) takasBas = 0;
  takasG = yeni;
  if (yeni != TG_KAPAT) takasCikis = false; // the wish to close the program belongs to that question alone
  for (HWND& a : takasA) a = nullptr;
  for (HWND c = GetWindow(takasPencere, GW_CHILD); c;) {
    const HWND s = GetWindow(c, GW_HWNDNEXT);
    DestroyWindow(c);
    c = s;
  }
  takasYer.clear();
  HWND odak = nullptr;
  auto alan = [&](int n, DWORD st, float x, float y) {
    takasA[n] = panelGirdi(P, WS_TABSTOP | st, TK_A1 + n, x, x == 456 ? 844.f : 420.f, y);
    SendMessageW(takasA[n], EM_LIMITTEXT, st & ES_PASSWORD ? 200 : 30, 0);
    if (!odak) odak = takasA[n];
  };
  auto geri = [&](const wchar_t* y) { panelDugme(P, y, TK_GERI, 0, 276, 720, 180, 52); };
  auto anaD = [&](const wchar_t* y, bool acik = true) {
    HWND d = panelDugme(P, y, TK_ANA, 1, 56, 720, 204, 52);
    EnableWindow(d, acik && !takasBekler);
  };
  if (yeni == TG_ILANLAR || yeni == TG_TAKASLAR) {
    const bool olur = takasAgi(takasYerim);
    panelDugme(P, D(L"İlanlar"), TK_ILANLAR, 0, 56, 172, 150, 40);
    panelDugme(P, (std::wstring(D(L"Takaslarım")) + (takasSoru.empty() ? L"" : L" (" + std::to_wstring(takasSoru.size()) + L")")).c_str(),
               TK_TAKASLAR, 0, 214, 172, 150, 40);
    EnableWindow(panelDugme(P, D(L"İlan ver"), TK_ILANVER, 0, 694, 172, 150, 40), olur && !kasasiYok(takasYerim));
    takasListe();
    int n = 0;
    for (const TakasYer& y : takasYer) {
      n++;
      if (y.tur == 2) continue;
      const TakasIlan* ilan = y.tur == 0 ? takasSatiri(takasIlan, y) : nullptr;
      const TakasSart* soru = y.tur == 1 ? takasSatiri(takasSoru, y) : nullptr;
      std::wstring s = ilan ? ilanYazi(*ilan) + L"\t" + (ilan->benim ? L"" : adresKisa(ilan->sahip)) : soru ? soruYazi(*soru) + L"\t" + takasSaat(soru->son) : L"";
      if (s.size() > 79) s.resize(79);
      panelDugme(P, s.c_str(), TK_SATIR + n - 1, 4, 44, y.y, 812, 42);
    }
    if (takasBas) panelDugme(P, D(L"Öncekiler"), TK_ONCE, 0, 534, 592, 150, 36);
    if (takasDevam) panelDugme(P, D(L"Sonrakiler"), TK_SONRA, 0, 694, 592, 150, 36);
    if (!takasYaz) {
      alan(0, ES_PASSWORD, 56, 658);
      anaD(kasasiYok(takasYerim) ? D(L"Cüzdan kur") : D(L"Masayı aç"), olur);
      panelDugme(P, D(L"Kapat"), TK_GIZLE, 0, 276, 720, 130, 52);
    } else {
      panelDugme(P, D(L"Gizle, masa açık kalsın"), TK_GIZLE, 1, 56, 720, 250, 52);
      panelDugme(P, D(L"Masayı kapat"), TK_MASA, 0, 322, 720, 170, 52);
    }
  } else if (yeni == TG_ISTEK) {
    alan(0, 0, 56, 434);
    if (takasSecili.en.n == takasSecili.jj.n) SetWindowTextW(takasA[0], tutarYaz(takasSecili.jj, false).c_str());
    anaD(D(L"Şartları göster"));
    geri(D(L"Geri"));
  } else if (yeni == TG_ONAY) {
    alan(0, 0, 56, 628);
    anaD(takasSart.adim == "take-offer" ? D(L"İsteği gönder") : takasSart.adim == "ask-seller" ? D(L"Evet, istesin") : D(L"Kilitle"), false);
    if (takasSart.red) panelDugme(P, D(L"Reddet"), TK_MASA, 0, 276, 720, 130, 52);
    panelDugme(P, D(L"Şimdi değil"), TK_GERI, 0, takasSart.red ? 422.f : 276.f, 720, 150, 52);
  } else if (yeni == TG_ILANVER) {
    panelDugme(P, takasSatar ? D(L"JJ satıyorum") : D(L"JJ istiyorum"), TK_YON, 0, 56, 252, 200, 44);
    panelDugme(P, (std::wstring(D(L"Karşılığı: ")) + genis(TAKAS_PARA[takasParaNo].ad)).c_str(), TK_PARA, 0, 272, 252, 220, 44);
    alan(0, 0, 56, 342);
    alan(1, 0, 456, 342);
    alan(2, ES_PASSWORD, 56, 434);
    anaD(D(L"İlanı ver"), takasAgi(takasYerim));
    geri(D(L"Geri"));
  } else if (yeni == TG_ILANIM) {
    alan(2, ES_PASSWORD, 56, 434);
    anaD(D(L"İlanı geri al"), takasAgi(takasYerim));
    geri(D(L"Geri"));
  } else {
    odak = panelDugme(P, D(L"Gizle, masa açık kalsın"), TK_GIZLE, 1, 56, 720, 250, 52);
    panelDugme(P, takasCikis ? D(L"Yine de kapat ve çık") : D(L"Yine de kapat"), TK_MASA, 0, 322, 720, 210, 52);
    panelDugme(P, D(L"Geri"), TK_GERI, 0, 548, 720, 130, 52);
  }
  parolaBos(); // new fields
  panelCiz(P);
  RedrawWindow(takasPencere, nullptr, nullptr, RDW_INVALIDATE | RDW_ALLCHILDREN);
  if (!denemeKay && takasOnde() && GetForegroundWindow() == takasPencere) SetFocus(odak ? odak : takasPencere);
}
static std::wstring takasParolaSoz; // why a password field of the desk was emptied; goes with the first letter
static void takasDe(const std::wstring& y) {
  takasSoz = y;
  if (takasPencere) panelCiz(takasPan);
}
static bool masaAyrildi();
static void masaAyrildiKoy(bool ayrildi);
static void takasKaydir(int yon) {
  if ((takasG != TG_ILANLAR && takasG != TG_TAKASLAR) || (yon > 0 ? !takasDevam : !takasBas)) return;
  std::wstring y;
  Silen ySil(y);
  if (takasA[0]) alanGenis(takasA[0], y);
  takasBas = std::max(0, takasBas + yon);
  const bool ayrildi = masaAyrildi();
  takasKur(takasG);
  if (takasA[0] && !y.empty()) SetWindowTextW(takasA[0], y.c_str());
  masaAyrildiKoy(ayrildi);
}
static void
takasTazele() { // something new has arrived: the view is made again if a list is open and nothing is being typed; a typed password is not lost
  if (takasG != TG_ILANLAR && takasG != TG_TAKASLAR) return;
  if (takasA[0] && GetWindowTextLengthW(takasA[0])) return;
  const HWND o = GetFocus();
  const int kim = o && GetParent(o) == takasPencere ? GetDlgCtrlID(o) : 0;
  takasKur(takasG);
  if (kim)
    if (HWND d = GetDlgItem(takasPencere, kim))
      if (!denemeKay) SetFocus(d);
}
static void takasSartAc(const TakasSart& s) {
  takasSart = s;
  takasKur(TG_ONAY);
}

// ---- lines from the desk
static void takasGeldi(const std::string& s) {
  if (s.empty() || s[0] != '{' || !jsonDogru(s)) return;
  const std::string tur = harfRakam(s, "type");
  if (tur == "state") {
    if (!takasHazir) {
      takasHazir = true;
      takasAcikMasa = true;
      haberGeri(HB_TAKAS); // what was said about a closed desk
      kayit("takas masasi acildi");
      takasSoz.clear();
    }
    std::vector<TakasAcik> eski;
    eski.swap(takasAcik);
    const std::vector<TakasSart> eskiSoru = std::move(takasSoru);
    takasSoru.clear();
    takasBenim.clear();
    for (const std::string& o : jsonDizi(jsonAlan(s, 0, "questions"))) {
      TakasSart q;
      if (sartOku(o, q)) takasSoru.push_back(q);
      else kayit("takas: okunamayan sart, gosterilmedi");
    }
    for (const std::string& o : jsonDizi(jsonAlan(s, 0, "swaps"))) {
      TakasAcik t;
      if (takasOku(o, t, false)) takasAcik.push_back(t);
    }
    for (const std::string& o : jsonDizi(jsonAlan(s, 0, "ended"))) {
      TakasAcik t;
      if (takasOku(o, t, true)) {
        takasAcik.push_back(t);
        bool yeni = true;
        for (const TakasAcik& e : eski)
          if (e.bitti && e.id == t.id) yeni = false;
        if (yeni) {
          takasSoz.clear();
          kayit("takas bitti: %s", takasDurumu(t.durum) ? t.durum.c_str() : "?");
          if (!takasOnde()) takasHaber("bitti", D(L"Bir takas bitti."));
        }
      }
    }
    for (const std::string& o : jsonDizi(jsonAlan(s, 0, "offers"))) {
      TakasIlan i;
      if (ilanOku(o, i)) {
        i.benim = true;
        takasBenim.push_back(i);
      }
    }
    takasSorun = harfRakam(s, "trouble");
    takasSayi = takasSuren();
    auto var = [](const std::vector<TakasSart>& l, const TakasSart& q) { return std::any_of(l.begin(), l.end(), [&](const TakasSart& e) { return e.takas == q.takas && e.adim == q.adim; }); };
    bool yine = false;
    if (!std::all_of(eskiSoru.begin(), eskiSoru.end(), [&](const TakasSart& e) { return var(takasSoru, e); })) yine = haberGeri(HB_SORU); // answered, or no longer asked. A notice does not know its question: all go, and those of the others are given again
    for (const TakasSart& q : takasSoru) {
      const bool yeni = !var(eskiSoru, q);
      if (yeni) kayit("takas: karar bekliyor (%s)", q.adim.c_str());
      if ((yeni || yine) && !takasOnde()) takasHaber("soru", takasSoruHaberi(), HB_SORU);
    }
    if (takasG == TG_ONAY && takasSart.adim != "take-offer" && !takasBekler) { // are the terms on the screen still the same
      const TakasSart* yeni = nullptr;
      bool ayni = false;
      for (const TakasSart& q : takasSoru) {
        if (q.ozet == takasSart.ozet) ayni = true;
        if (q.takas == takasSart.takas && q.adim == takasSart.adim) yeni = &q;
      }
      if (!ayni) {
        if (yeni) {
          takasSoz = D(L"Şartlar yenilendi. Yeniden bak, sonra tutarı yaz.");
          takasSartAc(*yeni);
        } else {
          takasSoz = D(L"Bu istek artık geçerli değil. Hiçbir şey yapılmadı.");
          takasKur(TG_TAKASLAR);
        }
      }
      return;
    }
    if (takasG == TG_KAPAT) {
      if (!takasSuren()) {
        takasSoz.clear();
        takasKur(TG_TAKASLAR);
      } else panelCiz(takasPan);
      return;
    }
    takasTazele();
    return;
  }
  if (tur == "terms") {
    TakasSart y;
    const std::string t = jsonAlan(s, 0, "terms");
    if (!t.empty() && t[0] == '{' && sartOku(t, y) && y.adim == "take-offer") {
      takasSart = y;
      takasSartIlk = true;
    }
    return;
  }
  if (tur == "answer") {
    if (!takasBekler || tamSayi(s, "to", -1) != takasBekler) return;
    takasBekler = 0;
    const bool oldu = jsonEvet(s, "ok");
    struct Bit {
      ~Bit() { takasRed = false; }
    } bit;
    const std::string neden = harfRakam(s, "error");
    kayit("takas: cevap %s", oldu ? D("evet") : D("hayir"));
    if (takasG == TG_ISTEK) {
      if (oldu && takasSartIlk) {
        takasSoz.clear();
        takasSartAc(takasSart);
      } else {
        takasSoz = takasRet(neden);
        std::wstring y;
        Silen ySil(y);
        if (takasA[0]) alanGenis(takasA[0], y);
        takasKur(neden == "changed" ? TG_ILANLAR : TG_ISTEK);
        if (takasG == TG_ISTEK && takasA[0]) SetWindowTextW(takasA[0], y.c_str());
        if (neden == "changed") takasYenile();
      }
      takasSartIlk = false;
      return;
    }
    if (oldu) {
      takasSoz = takasRed                         ? D(L"Reddettin. İlandaki yer başkasına açıldı.")
                 : takasSart.adim == "take-offer" ? D(L"İsteğin gitti. Cevap gelince burada yazar.")
                                                  : D(L"Oldu. İlerleyişi burada yazar.");
      takasKur(TG_TAKASLAR);
    } else {
      takasSoz = takasRet(neden);
      takasKur(takasSart.adim == "take-offer" ? TG_ILANLAR : TG_TAKASLAR);
    }
    return;
  }
}
static void takasBitti(const std::string& hata) { // the process ended by itself: wrong password, no node, or the program closed
  takasKapat();
  haberGeri(HB_SORU);
  std::string e;
  if (const std::string h = hataSatiri(hata); !h.empty()) {
    e = hataTurkce(h);
    if (e.rfind("HATA: ", 0) == 0) e = e.substr(strlen("HATA: "));
  }
  takasSoz = !e.empty() ? genis(e) : std::wstring(D(L"Masa kapandı. Açık takasın varsa yeniden aç."));
  kayit("takas masasi kendi kapandi");
  if (!takasOnde()) takasHaber("masa kapandi", D(L"Takas masası kapandı."));
  takasKur(TG_ILANLAR);
  takasOkut();
}

// ---- buttons
static bool takasYerDegisti() { // chosen since the window was drawn: shown first, done only at the next press
  if (!takasYerEski()) return false;
  takasYereGec(true);
  takasOkut();
  return true;
}
static void takasMasaAc() {
  if (takasYaz || takasYerDegisti()) return;
  if (kasasiYok(takasYerim)) {
    kasaPenceresiAc();
    return;
  }
  if (!takasAgi(takasYerim)) return;
  std::string parola = alanOku(takasA[0]);
  Silen parolaSil(parola);
  if (parola.empty()) {
    takasDe(D(L"Önce kasa parolanı yaz."));
    if (!denemeKay) SetFocus(takasA[0]);
    return;
  }
  SetWindowTextW(takasA[0], L"");
  std::string g = cuzdanGirdi({"swap-room"}, parola, dar(takasEk), takasYerim);
  Silen gSil(g);
  g += "\n"; // room was kept for it
  const bool oldu = takasSurec(g);
  takasSoz = oldu ? D(L"Masa açılıyor, ilk tur bir dakika sürebilir…") : D(L"Cüzdan programı açılamadı. Bu programın yanında jjnet.exe var mı?");
  takasKur(TG_TAKASLAR);
}
static void takasIlanIsi(std::vector<std::string> kalan,
                         const std::string& ek) { // post an offer, take it back: a command of its own, with its own password
  if (takasYerDegisti()) return;
  if (!takasAgi(takasYerim)) {
    takasDe(takasYok(takasYerim));
    return;
  }
  std::string parola = alanOku(takasA[2]);
  Silen parolaSil(parola);
  if (parola.empty()) {
    takasDe(D(L"Önce kasa parolanı yaz."));
    return;
  }
  SetWindowTextW(takasA[2], L"");
  std::string g = cuzdanGirdi(kalan, parola, ek + dar(takasEk), takasYerim);
  Silen gSil(g);
  takasBekler = -1;
  const int no = takasYerNo;
  EnableWindow(GetDlgItem(takasPencere, TK_ANA), FALSE);
  takasDe(D(L"İlan ağa veriliyor…"));
  DWORD kod = 1;
  const bool geri = kalan[0] == "offer-cancel";
  const std::string c = cuzdanYap(g, kod);
  takasBekler = 0;
  if (!takasPencere) return;
  if (no != takasYerNo) { // the window was closed and opened again meanwhile: it speaks of its own place, and its list will show the offer
    takasKur(takasG);
    return;
  }
  if (kod) {
    const std::string h = hataSatiri(c);
    std::string e = h.empty() ? "" : hataTurkce(h);
    if (e.rfind("HATA: ", 0) == 0) e = e.substr(strlen("HATA: "));
    takasSoz = e.empty() ? std::wstring(D(L"İlan verilemedi.")) : genis(e);
    EnableWindow(GetDlgItem(takasPencere, TK_ANA), TRUE);
    panelCiz(takasPan);
    return;
  }
  takasSoz = geri       ? D(L"İlanın geri alındı.")
             : takasYaz ? D(L"İlanın tahtada. Biri kabul edince burada sorulur.")
                        : D(L"İlanın tahtada. Kabul edenlere cevap verebilmek için masayı aç.");
  takasKur(TG_ILANLAR);
  takasOkut(); // the sentence speaks of this place: it stays on the screen until the timer or a press looks for another one
}
static void takasAnaDugme() {
  if (takasBekler) return;
  if (takasG == TG_ILANLAR || takasG == TG_TAKASLAR) {
    if (!takasYaz) takasMasaAc();
  } else if (takasG == TG_ISTEK) {
    const long long n = tutarOku(alanOku(takasA[0]), 8);
    if (n < takasSecili.en.n || n > takasSecili.jj.n) {
      takasDe(D(L"Bu tutar ilanın sınırları içinde değil."));
      return;
    }
    takasSartIlk = false;
    if (!takasSoyle("{\"do\":\"take\",\"offer\":\"" + takasSecili.id + "\",\"jj\":\"" + tutarSade(n, 8) + "\"")) return;
    EnableWindow(GetDlgItem(takasPencere, TK_ANA), FALSE);
    takasDe(D(L"Şartlar hazırlanıyor, bir dakika sürebilir…"));
  } else if (takasG == TG_ONAY) {
    if (!takasTutuyor()) return;
    const long long n = tutarOku(alanOku(takasA[0]), takasSart.ver.hane); // the amount sent is the one the user typed
    if (!takasSoyle("{\"do\":\"yes\",\"terms\":\"" + takasSart.ozet + "\",\"amount\":\"" + tutarSade(n, takasSart.ver.hane) + "\"")) return;
    for (int i : {TK_ANA, TK_MASA, TK_GERI, TK_A1})
      if (HWND d = GetDlgItem(takasPencere, i)) EnableWindow(d, FALSE);
    takasDe(D(L"Cüzdan şartları yeniden denetliyor, bir dakika sürebilir…"));
  } else if (takasG == TG_ILANVER) {
    const TakasPara& p = TAKAS_PARA[takasParaNo];
    const long long a = tutarOku(alanOku(takasA[0]), 8), b = tutarOku(alanOku(takasA[1]), p.hane);
    if (a < 100000000 || b < 0) {
      takasDe(a < 100000000 ? D(L"JJ tutarı en az 1 olmalı.") : D(L"Karşılık tutarını yaz."));
      return;
    }
    int sira = 0;
    std::vector<TakasIlan> l = takasBenim;
    for (const TakasIlan& i : takasIlan)
      if (i.benim) l.push_back(i);
    for (bool dolu = true; dolu && sira < 10;) {
      dolu = false;
      for (const TakasIlan& i : l)
        if (i.sira == sira) dolu = true;
      if (dolu) sira++;
    }
    if (sira == 10) {
      takasDe(D(L"En çok 10 ilanın olabilir. Önce birini geri al."));
      return;
    }
    const std::string enAz = tutarSade(std::min(a, 100000000LL), 8);
    takasIlanIsi({"offer-post", takasSatar ? "sell" : "buy", tutarSade(a, 8), p.ad, tutarSade(b, p.hane)},
                 ",\"slot\":\"" + std::to_string(sira) + "\",\"least\":\"" + enAz + "\"");
  } else if (takasG == TG_ILANIM) takasIlanIsi({"offer-cancel"}, ",\"slot\":\"" + std::to_string(takasSecili.sira) + "\"");
}
static void takasKomut(int k) {
  if (k == TK_ANA) {
    takasAnaDugme();
    return;
  }
  if (takasBekler && k != TK_GIZLE) return;
  if ((k == TK_ILANVER || k >= TK_SATIR) && takasYerDegisti()) return;
  if (k >= TK_ILANLAR && k <= TK_ILANVER) takasSoz.clear();
  if (k == TK_ONCE) takasKaydir(-(int)std::max<size_t>(1, takasYer.size()));
  else if (k == TK_SONRA) takasKaydir((int)std::max<size_t>(1, takasYer.size()));
  else if (k == TK_ILANLAR) takasKur(TG_ILANLAR);
  else if (k == TK_TAKASLAR) takasKur(TG_TAKASLAR);
  else if (k == TK_ILANVER) takasKur(TG_ILANVER);
  else if (k == TK_GIZLE) {
    takasCikis = false;
    if (takasYaz) {
      ShowWindow(takasPencere, SW_HIDE);
      if (takasG != TG_ONAY && takasG != TG_ILANLAR) takasKur(TG_TAKASLAR);
    } else DestroyWindow(takasPencere);
  } else if (k == TK_MASA && takasG == TG_ONAY) {
    if (takasSoyle("{\"do\":\"no\",\"terms\":\"" + takasSart.ozet + "\"")) {
      takasRed = true;
      for (int i : {TK_ANA, TK_MASA, TK_GERI, TK_A1})
        if (HWND d = GetDlgItem(takasPencere, i)) EnableWindow(d, FALSE);
      takasDe(D(L"Reddediliyor…"));
    }
  } else if (k == TK_MASA) {
    if (takasG != TG_KAPAT && takasSuren()) {
      takasSoz.clear();
      takasKur(TG_KAPAT);
      return;
    }
    const bool cik = takasCikis;
    takasCikis = false;
    takasKapat();
    takasSoz.clear();
    if (cik) {
      DestroyWindow(takasPencere);
      kapat();
      return;
    }
    takasKur(TG_ILANLAR);
    takasYenile();
  } else if (k == TK_GERI) {
    takasCikis = false;
    takasSoz.clear();
    if (takasG == TG_ONAY && takasSart.adim == "take-offer") takasSoyle("{\"do\":\"leave\""), takasBekler = 0;
    takasKur(takasG == TG_KAPAT || (takasG == TG_ONAY && takasSart.adim != "take-offer") ? TG_TAKASLAR : TG_ILANLAR);
  } else if (k == TK_YON || k == TK_PARA) {
    std::wstring y[3];
    for (int i = 0; i < 3; i++) alanGenis(takasA[i], y[i]);
    if (k == TK_YON) takasSatar = !takasSatar;
    else {
      takasParaNo = (takasParaNo + 1) % 2;
      y[1].clear();
    }
    const bool ayrildi = masaAyrildi();
    takasKur(TG_ILANVER);
    for (int i = 0; i < 3; i++) {
      SetWindowTextW(takasA[i], y[i].c_str());
      sil(y[i]);
    }
    masaAyrildiKoy(ayrildi);
  } else if (k >= TK_SATIR && k < TK_SATIR + (int)takasYer.size()) {
    const TakasYer y = takasYer[k - TK_SATIR];
    takasSoz.clear();
    if (y.tur > 1) return;
    const TakasIlan* ilan = y.tur == 0 ? takasSatiri(takasIlan, y) : nullptr;
    const TakasSart* soru = y.tur == 1 ? takasSatiri(takasSoru, y) : nullptr;
    if (!ilan && !soru) { // gone since the rows were drawn
      takasSoz = D(L"Liste bu arada değişti. Yeni haline bak.");
      takasKur(takasG);
      return;
    }
    if (soru) {
      takasSartAc(TakasSart(*soru));
      return;
    }
    takasSecili = *ilan;
    if (takasSecili.benim) takasKur(TG_ILANIM);
    else if (!takasHazir) takasDe(D(L"Bu ilan için önce aşağıdan masayı aç."));
    else takasKur(TG_ISTEK);
  }
}
static LRESULT CALLBACK takasIslem(HWND h, UINT m, WPARAM w, LPARAM l) {
  LRESULT s;
  if (panelOrtak(takasPan, h, m, w, l, s)) return s;
  if (m >= TKM_SATIR && m <= TKM_IS) {
    std::string y;
    if (!takasPostaAl(l, y)) return 0;
    if (m == TKM_SATIR) {
      if ((int)w == takasNesil && takasYaz) takasGeldi(y);
    } else if (m == TKM_BITTI) {
      if ((int)w == takasNesil && takasYaz) takasBitti(y);
    } else if (m == TKM_ILAN || m == TKM_ACIK) {
      if ((int)w != takasYerNo) return 0; // read for a place that is no longer on the screen
    }
    if (m == TKM_ILAN) {
      const std::wstring okunamadi = D(L"İlanlar okunamadı. Düğümün kapalı ya da yanındaki jjnet.exe eski olabilir. Kendiliğinden yeniden denenir.");
      takasIlanOkunuyor = false;
      if (y.empty()) {
        if (!takasIlanVar && takasSoz.empty()) takasDe(okunamadi);
        return 0;
      }
      if (takasSoz == okunamadi) takasSoz.clear(); // any other sentence, such as that the network has changed, stays
      const size_t satir = y.find('\n');
      if (satir) takasBenAdres = y.substr(0, satir);
      y.erase(0, satir + 1);
      std::vector<TakasIlan> l2;
      for (const std::string& o : jsonDizi(jsonAlan(y, 0, "offers"))) {
        TakasIlan i;
        if (ilanOku(o, i)) {
          for (const TakasIlan& b : takasBenim)
            if (b.sahip == i.sahip) i.benim = true;
          l2.push_back(i);
        }
      }
      for (TakasIlan& i : l2)
        if (i.sahip == takasBenAdres) i.benim = true; // an address stands in every offer (ilanOku), so an unknown one of ours is nobody's
      std::stable_sort(l2.begin(), l2.end(), [](const TakasIlan& a, const TakasIlan& b) { return a.benim != b.benim ? a.benim : a.satar > b.satar; });
      bool ayni = takasIlanVar && l2.size() == takasIlan.size();
      for (size_t i = 0; ayni && i < l2.size(); i++) ayni = l2[i].id == takasIlan[i].id;
      takasIlan = std::move(l2);
      takasIlanVar = true;
      if (!ayni && takasG == TG_ILANLAR) takasTazele();
    } else if (m == TKM_ACIK && !takasYaz) {
      if (y.empty()) return 0;
      std::vector<TakasAcik> a;
      for (const std::string& o : jsonDizi(jsonAlan(y, 0, "swaps"))) {
        TakasAcik t;
        if (takasOku(o, t, false)) a.push_back(t);
      }
      takasAcik = std::move(a);
      if (takasG == TG_TAKASLAR) takasTazele();
    }
    return 0;
  }
  switch (m) {
  case DM_GETDEFID: return MAKELONG(takasG == TG_KAPAT ? TK_GIZLE : TK_ANA, DC_HASDEFID);
  case WM_COMMAND:
    if (HIWORD(w) == EN_CHANGE) {
      const bool parola = GetWindowLongW((HWND)l, GWL_STYLE) & ES_PASSWORD;
      parolaBos();
      if (!takasParolaSoz.empty() && parola && GetWindowTextLengthW((HWND)l)) {
        const bool duruyor = takasSoz == takasParolaSoz;
        takasParolaSoz.clear();
        if (duruyor) takasDe(L"");
      }
      if (!takasSoz.empty() && takasSoz != takasParolaSoz && !takasBekler && (takasG == TG_ISTEK || takasG == TG_ILANVER) && GetFocus() == (HWND)l) takasDe(L"");
      if (takasG == TG_ONAY)
        if (HWND d = GetDlgItem(h, TK_ANA)) {
          EnableWindow(d, takasTutuyor() && !takasBekler);
          InvalidateRect(d, nullptr, FALSE);
        }
    } else if (LOWORD(w) == IDCANCEL) SendMessageW(h, WM_CLOSE, 0, 0);
    else if (HIWORD(w) == BN_CLICKED) takasKomut(LOWORD(w));
    return 0;
  case WM_MOUSEWHEEL: takasKaydir(GET_WHEEL_DELTA_WPARAM(w) < 0 ? 1 : -1); return 0;
  case WM_TIMER: takasYenile(); return 0;
  case WM_CLOSE:
    if (takasYaz) {
      takasCikis = false;
      ShowWindow(h, SW_HIDE);
    } else DestroyWindow(h);
    return 0;
  case WM_DESTROY:
    KillTimer(h, 1);
    takasKapat();
    takasPencere = nullptr;
    for (HWND& a : takasA) a = nullptr;
    panelKapat(takasPan);
    return 0;
  }
  return DefWindowProcW(h, m, w, l);
}
static void takasAc() {
  haberGeri(HB_SORU | HB_TAKAS);
  if (takasPencere) {
    ShowWindow(takasPencere, denemeKay ? SW_SHOWNA : SW_SHOW);
    if (!denemeKay) SetForegroundWindow(takasPencere);
    if (!takasSoru.empty() && takasG == TG_ILANLAR) takasKur(TG_TAKASLAR);
    return;
  }
  if (!panelAc(takasPan, L"JJTakas", korunan<takasIslem>, D(L"JJ cüzdanı: takas masası"), 900, 800, 0, takasCizim)) return;
  takasPencere = takasPan.p;
  takasIlan.clear();
  takasBenim.clear();
  takasBenAdres.clear();
  takasAcik.clear();
  takasIlanVar = takasIlanOkunuyor = false;
  takasSoz.clear();
  takasBas = 0;
  takasYerim = simdikiKasa();
  takasYerNo++;
  takasKur(TG_ILANLAR);
  panelGoster(takasPan);
  if (!denemeKay && takasA[0]) SetFocus(takasA[0]);
  SetTimer(takasPencere, 1, 20000, nullptr);
  takasYenile();
}
// when the program closes: if a swap is locked it is asked about first. true: do not close now
static bool takasDurdurur() {
  if (takasYaz && takasBekler > 0 && takasG == TG_ONAY && takasSart.adim != "take-offer") {
    takasAc();
    return true;
  } // the yes is at the wallet now: no closing before it is known whether something was locked
  if (!takasYaz || !takasSuren()) {
    if (takasPencere) DestroyWindow(takasPencere);
    return false;
  }
  takasAc();
  takasCikis = true;
  takasSoz.clear();
  takasKur(TG_KAPAT);
  return true;
}
static std::wstring takasNotu() {
  return takasAcikMasa ? takasSayi ? yerKoy(D(L"Takas masası açık · süren takas: {1}"), std::to_wstring(takasSayi.load()))
                                   : std::wstring(D(L"Takas masası açık."))
                       : std::wstring(D(L"JJ ile başka bir ağın parası, kimseye emanet edilmeden. Şimdilik yalnız deneme paraları."));
}
// while the desk is closed: if an open swap waits for the password a notice comes from the icon next to the clock (once at the start, once more in the last three hours, and again and again when money can be lost now)
static void takasDongu() {
  std::map<std::string, TakasDendi> dendi;
  for (int s = 0; calisiyor; s++) {
    Sleep(1000);
    if (takasAcikMasa) dendi.clear(); // it was open meanwhile: closed again, it is said again
    if (s < 20 || s % 300 != 20) continue;
    KasaYeri yer = simdikiKasa();
    if (takasAcikMasa || demo || !agVar || !takasAgi(yer)) continue;
    yer.hesap = 0; // the swaps of every account
    const std::wstring& k = yer.yol;
    if (k.empty() || GetFileAttributesW((k.substr(0, k.find_last_of(L'\\')) + L"\\takas").c_str()) == INVALID_FILE_ATTRIBUTES) continue;
    std::string g = cuzdanGirdi({"swaps"}, "", ",\"data\":\"1\"", yer);
    Silen gSil(g);
    DWORD kod;
    const std::string c = calistirIs(jjnetKomutu(), g, kod);
    const size_t i = c.find("{\"type\":\"open\"");
    if (kod || i == std::string::npos) continue;
    const std::string acik = c.substr(i, jsonAtla(c, i) - i);
    if (!jsonDogru(acik)) continue;
    std::vector<TakasAcik> l;
    for (const std::string& o : jsonDizi(jsonAlan(acik, 0, "swaps"))) {
      TakasAcik t;
      if (takasOku(o, t, false) && t.kilitli) l.push_back(t);
    }
    const long long simdi = _time64(nullptr) * 1000;
    if (takasAcikMasa) continue; // opened while the swaps were read
    if (const int i = takasUyar(l, simdi, GetTickCount64(), dendi); i >= 0) takasHaber("acik takas", takasAcikHaberi(l[i], simdi));
  }
}
#ifdef JJ_DENETIM
// check build: opens the window outside the screen and does the steps in order, separated by ';': ilan | masa | soru | bitti (wait) · dugme:<id> · yaz:<field>:<text> · resim:<png> · besle:<file> (sample lines) · bekle:<ms>
// --takas-tam 1: while the whole picture runs outside the screen · kapat: as if the picture were closed · agdegis: as if another network were chosen in the menu (only with a locked swap) · uyari: waits for the warning · ag:<name>: as if another network were chosen · zaman: the timer · gun:<n>: the date of the computer jumps by so many days · yazili:<field>: how much is typed there · soz: which place and which sentence the window has · cikti: waits for the end of the picture
// isim:<name>: buys that name in the room (--parola-dene, --onay-dene dogru) · kapan:<id>: presses a button of the window that asks before closing, 0: there must be none, <id>:<png>: an image of it first · aggec: another network, without a locked swap · mesgul:<ms>: a job is waited for
// gonder:<address>: sends 1.5 there in the room, as isim:; the steps after it are done while that is waited for · enter:<id>: the last step after gonder: the key Enter on a button of the window that asks, for the loop that waits · oturum:<0|1>: what Windows hears when it wants to end
static HWND kapanisPenceresi() {
  HWND p = nullptr;
  DWORD kim = 0;
  while ((p = FindWindowExW(nullptr, p, L"JJKapanis", nullptr)) != nullptr && (GetWindowThreadProcessId(p, &kim), kim != GetCurrentProcessId())) {}
  return p;
}
static std::wstring gonderKalan;
static int gonderSonuc = 0;
static int takasAdimlar(const std::wstring& adimlar);
static int takasDene(const std::wstring& adimlar) {
  denemeKay = 30000;
  denetim = true;
  takasAc();
  return takasPencere ? takasAdimlar(adimlar) : 1;
}
static int takasAdimlar(const std::wstring& adimlar) {
  size_t i = 0;
  static bool cikti = false;
  auto don = [](DWORD ms) {
    MSG m;
    const DWORD bas = GetTickCount();
    do {
      while (PeekMessageW(&m, nullptr, 0, 0, PM_REMOVE)) {
        if (m.message == WM_QUIT) cikti = true;
        TranslateMessage(&m);
        DispatchMessageW(&m);
      }
      Sleep(10);
    } while (GetTickCount() - bas < ms);
  };
  while (i <= adimlar.size()) {
    size_t j = adimlar.find(L';', i);
    if (j == std::wstring::npos) j = adimlar.size();
    const std::wstring a = adimlar.substr(i, j - i);
    i = j + 1;
    if (a.empty()) continue;
    const size_t k = a.find(L':');
    const std::wstring ne = a.substr(0, k), v = k == std::wstring::npos ? L"" : a.substr(k + 1);
    gunluk("takas-dene: %s", ne == L"yaz" ? "yaz" : dar(a).c_str());
    if (ne == L"kapat") PostMessageW(ana, WM_APP + 11, 0, 0);
    else if (ne == L"agdegis") {
      if (!takasSuren()) return 6;
      AgSecenek b{};
      b.kapi = 1;
      b.acik = true;
      agGec(b);
      if (takasG != TG_KAPAT) return 7;
    } else if (ne == L"aggec") {
      AgSecenek b{};
      b.kapi = 1;
      b.acik = true;
      agGec(b);
    } else if (ne == L"mesgul") {
      denemeMesgul = _wtoi(v.c_str());
      PostMessageW(ana, WM_APP + 6, 0, 0);
    } else if (ne == L"isim") {
      ozellikAc(3);
      don(1500);
      if (!ozPencere || !ozAna) return 8;
      SetWindowTextW(ozAlan[0], v.c_str());
      SetWindowTextW(ozParola, denemeParola.c_str());
      SendMessageW(ozPencere, WM_COMMAND, GetDlgCtrlID(ozAna), (LPARAM)ozAna);
      if (!isimSuruyor) return 9;
      odaEksikBak();
      gunluk("takas-dene: isim, eksik: %s.", dar(odaEksikYazi).c_str());
    } else if (ne == L"gonder") {
      ozellikAc(0);
      don(1500);
      if (!ozPencere || !ozAna) return 8;
      SetWindowTextW(ozAlan[0], v.c_str());
      SetWindowTextW(ozAlan[1], L"1.5");
      SetWindowTextW(ozParola, denemeParola.c_str());
      gonderKalan = i <= adimlar.size() ? adimlar.substr(i) : L"";
      gonderSonuc = 12; // it was never on its way
      SetTimer(nullptr, 0, 200, [](HWND, UINT, UINT_PTR no, DWORD) {
        if (!paraYolda) return;
        KillTimer(nullptr, no);
        odaEksikBak();
        gunluk("takas-dene: odeme, eksik: %s.", dar(odaEksikYazi).c_str());
        gonderSonuc = takasAdimlar(gonderKalan);
        if (gonderSonuc) ExitProcess(gonderSonuc);
      });
      SendMessageW(ozPencere, WM_COMMAND, GetDlgCtrlID(ozAna), (LPARAM)ozAna);
      return gonderSonuc;
    } else if (ne == L"enter") {
      const HWND d = GetDlgItem(kapanisPenceresi(), _wtoi(v.c_str()));
      if (!d) return 10;
      PostMessageW(d, WM_KEYDOWN, VK_RETURN, 0);
      return 0;
    } else if (ne == L"oturum") {
      if (SendMessageW(ana, WM_QUERYENDSESSION, 0, 0) != _wtoi(v.c_str())) return 11;
    } else if (ne == L"kapan") {
      const HWND p = kapanisPenceresi();
      const int no = _wtoi(v.c_str());
      if (!p != !no) return 10;
      if (const size_t r = v.find(L':'); p && r != std::wstring::npos) panelGoruntu(p, v.substr(r + 1));
      if (p) SendMessageW(GetDlgItem(p, no), BM_CLICK, 0, 0);
    } else if (ne == L"ag") { // as if another network were chosen, or the node named another one
      std::lock_guard<std::mutex> kl(agKilit);
      agAgi = dar(v);
      agDenemeIsaret = false;
      agAgiVar = true;
    } else if (ne == L"zaman") SendMessageW(takasPencere, WM_TIMER, 1, 0);
    else if (ne == L"yazili") gunluk("takas-dene: alan %s: %d harf", dar(v).c_str(), takasA[_wtoi(v.c_str())] ? GetWindowTextLengthW(takasA[_wtoi(v.c_str())]) : -1);
    else if (ne == L"soz") gunluk("takas-dene: yer: %s; ilan: %d; soz: %s", takasYerim.ag.c_str(), (int)takasIlan.size(), dar(takasSoz).c_str());
    else if (ne == L"dugme") {
      HWND d = GetDlgItem(takasPencere, _wtoi(v.c_str()));
      if (!d || !IsWindowEnabled(d)) {
        gunluk("takas-dene: dugme yok ya da kapali; soz: %s", dar(takasSoz).c_str());
        return 2;
      }
      SendMessageW(d, BM_CLICK, 0, 0);
    } else if (ne == L"donuk") {
      HWND d = GetDlgItem(takasPencere, _wtoi(v.c_str()));
      if (d && IsWindowEnabled(d)) return 5;
    } else if (ne == L"yaz") {
      const int n = _wtoi(v.c_str());
      if (!takasA[n]) return 3;
      SetWindowTextW(takasA[n], v.substr(2).c_str());
      SendMessageW(takasPencere, WM_COMMAND, MAKEWPARAM(TK_A1 + n, EN_CHANGE), (LPARAM)takasA[n]);
    } else if (ne == L"resim") panelGoruntu(takasPencere, v);
    else if (ne == L"gun") denemeGun = _wtoi(v.c_str());
    else if (ne == L"bekle") don((DWORD)_wtoi(v.c_str()));
    else if (ne == L"besle") {
      std::string b = dosyaOku(v);
      if (!takasYaz && b.find("\"type\":\"state\"") != std::string::npos) {
        takasYaz = CreateEventW(nullptr, TRUE, FALSE, nullptr);
        takasNesil++;
      }
      size_t x = 0;
      while (x < b.size()) {
        size_t y = b.find('\n', x);
        if (y == std::string::npos) y = b.size();
        const std::string l = b.substr(x, y - x);
        x = y + 1;
        if (l.empty()) continue;
        const UINT m = l.find("{\"type\":\"offers\"") == 0 ? TKM_ILAN : l.find("{\"type\":\"open\"") == 0 ? TKM_ACIK : TKM_SATIR;
        SendMessageW(takasPencere, m, m == TKM_SATIR ? takasNesil : takasYerNo, takasPostaNo(l));
      }
    } else {
      const DWORD bas = GetTickCount();
      bool oldu = false;
      while (!oldu && GetTickCount() - bas < 240000) {
        don(100);
        oldu = ne == L"ilan"      ? !takasIlan.empty()
               : ne == L"masa"    ? takasHazir
               : ne == L"soru"    ? !takasSoru.empty()
               : ne == L"onay"    ? takasG == TG_ONAY
               : ne == L"liste"   ? takasG == TG_TAKASLAR && !takasBekler
               : ne == L"kapali"  ? !takasYaz
               : ne == L"uyari"   ? takasG == TG_KAPAT
               : ne == L"kilitli" ? takasSuren() > 0
               : ne == L"cikti"   ? cikti
                                  : std::any_of(takasAcik.begin(), takasAcik.end(), [](const TakasAcik& t) { return t.bitti; });
      }
      if (!oldu) {
        gunluk("takas-dene: olmadi: %s; soz: %s", dar(ne).c_str(), dar(takasSoz).c_str());
        return 4;
      }
    }
  }
  gunluk("takas-dene: tamam; soz: %s", dar(takasSoz).c_str());
  if (takasPencere) DestroyWindow(takasPencere);
  return 0;
}
#endif
