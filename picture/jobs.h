// ---------------------------------------------------------------- colour windows: each colour has a feature
// Amber wallet and mining · turquoise messages · green mail · violet sites and names. A click on the colour opens its window.
// The work is done by the wallet program (jjnet.exe next to this one); the password and what was typed go to it through a pipe as a single record (never on a command line).
struct Ozellik {
  const wchar_t* baslik;
  const wchar_t* aciklama;
  const wchar_t* liste;
  const wchar_t* alan[3];
  int dosyaAlani, cokSatir;
  const wchar_t* sekme[5];
  const wchar_t* dugme[5];
  const char* komut[5];
  const char* alanlar[5];
  bool parola[5];
  const wchar_t* notlar[5];
  const char* acilis;
};
static const Ozellik OZELLIK_TR[4] = {
    {L"Kehribar · cüzdan ve kazma",
     L"JJ'lerin burada durur; kazılan her blokta payın bu cüzdana yazılır.",
     L"Hesapların",
     {L"Kime (isim ya da jj1 adres)", L"Miktar (JJ)", nullptr},
     -1,
     -1,
     {L"Gönder", L"Bakiye", L"Hareketler", L"Kazma", L"Takas"},
     {L"JJ gönder", L"Bakiyeyi yenile", L"Listeyi yenile", L"Kazmaya başla", L"Takas masası"},
     {"send", "balance", "history", "#kazma", "#takas"},
     {"01", "", "", "", ""},
     {true, false, false, false, false},
     {L"Bir sonraki blokta işlenir; küçük bir ağ ücreti ödenir.", L"Bir hesaba tıklarsan adresi kopyalanır.",
      L"Son 3000 blokta gelen, giden ve kazanılan JJ. Bir satıra tıklarsan karşı tarafın adresi kopyalanır.", L"", L""},
     "balance"},
    {L"Turkuaz · mesaj",
     L"Şifreli kısa mesaj. Yalnız alıcı açabilir; mesajlar bir hafta saklanır.",
     L"Mesajlar",
     {L"Kime (isim ya da jj1 adres)", L"Mesaj", nullptr},
     -1,
     1,
     {L"Mesaj yaz", L"Gelenler", nullptr},
     {L"Mesajı gönder", L"Gelenleri oku", nullptr},
     {"msg-send", "msg-read", nullptr},
     {"01", "", ""},
     {true, true, false},
     {L"Ağdaki düğümler içeriği de göndereni de göremez.", L"Son bir haftanın mesajları açılır.", nullptr},
     nullptr},
    {L"Yeşil · mail",
     L"Şifreli mail: konulu, uzun, otuz gün saklanır. Yalnız JJ ağı içinde gider.",
     L"Mailler",
     {L"Kime (isim ya da jj1 adres)", L"Konu", L"Metin"},
     -1,
     2,
     {L"Mail yaz", L"Gelen kutusu", nullptr},
     {L"Maili gönder", L"Kutuyu oku", nullptr},
     {"mail-send", "mail-read", nullptr},
     {"012", "", ""},
     {true, true, false},
     {L"Mail adresin JJ ismin ya da adresindir.", L"Kutun parolanla açılır.", nullptr},
     nullptr},
    {L"Menekşe · site ve isim",
     L"İsmin; cüzdanının, sayfanın, mailinin ve mesajının adresi olur.",
     L"İsimlerin",
     {L"İsim (küçük harf, rakam, tire)", L"Sayfa başlığı", L"Sayfa yazısı (her satır bir paragraf)"},
     -1,
     2,
     {L"İsim al", L"Sayfa yaz", L"Klasörden site", L"Sitemi aç", L"Devret"},
     {L"İsmi al", L"Sayfayı yayınla", L"Klasör seç ve yayınla", L"Sitemi aç", L"İsmi devret"},
     {"name-register", "#sayfa", "#klasor", "#ac", "name-transfer"},
     {"0", "12", "", "", "01"},
     {true, true, true, false, true},
     {L"İsim bir yıl senin olur; ücreti yakılır.", L"Sayfan ağdaki düğümlerde durur.",
      L"İçinde index.html olan klasör; resim, stil ve kod birlikte gider.", L"İsim boşsa cüzdan adresinle açılır.",
      L"Site, mail ve mesaj adresi yeni sahibine geçer."},
     "names"},
};
static Ozellik OZELLIK[4];
static void dilKur() { // after a change of language: the texts of the colour windows again
  ingilizce = dilAyari == 2 || (dilAyari != 1 && PRIMARYLANGID(GetUserDefaultUILanguage()) != LANG_TURKISH);
  for (int i = 0; i < 4; i++) {
    Ozellik o = OZELLIK_TR[i];
    auto c = [](const wchar_t*& y) {
      if (y) y = D(y);
    };
    c(o.baslik);
    c(o.aciklama);
    c(o.liste);
    for (auto& y : o.alan) c(y);
    for (auto& y : o.sekme) c(y);
    for (auto& y : o.dugme) c(y);
    for (auto& y : o.notlar) c(y);
    OZELLIK[i] = o;
  }
}
static HWND ozPencere = nullptr, ozCikti = nullptr, ozAlan[3] = {nullptr, nullptr, nullptr}, ozParola = nullptr, ozHesap = nullptr, ozSerit = nullptr;
static int ozRenk = 0;
static std::atomic<int> seciliHesap{0};
static int odaNo = 0; // counts the rooms that were opened and left: whoever has waited for the wallet writes into the room only if it is still the same (while it waits, messages go on)
static HBRUSH ozFirca = nullptr;
enum {
  O_ALAN = 201,
  O_PAROLA = 210,
  O_HESAP = 211,
  O_DUGME = 220,
  O_SEC = 230,
  O_AYAR = 240
}; // O_AYAR + 0 one thread less, + 1 one more, + 2 only while idle
static HFONT yaziTipi() {
  if (!kYazi) {
    NONCLIENTMETRICSW nm{};
    nm.cbSize = sizeof nm;
    SystemParametersInfoW(SPI_GETNONCLIENTMETRICS, sizeof nm, &nm, 0);
    kYazi = CreateFontIndirectW(&nm.lfMessageFont);
  }
  return kYazi;
}
static std::string jsonMetin(const std::string& k) {
  std::string o;
  o.reserve(k.size() * 6 + 2); // it can be a password: growing would leave copies behind
  o = '"';
  char t[8];
  for (unsigned char c : k) {
    if (c == '"' || c == '\\') {
      o += '\\';
      o += (char)c;
    } else if (c == '\n') o += "\\n";
    else if (c == '\r') o += "\\r";
    else if (c == '\t') o += "\\t";
    else if (c < 0x20) {
      sprintf(t, "\\u%04x", c);
      o += t;
    } else o += (char)c;
  }
  return o + "\"";
}
// the single record that goes to the wallet program through the pipe (password inside; the command line stays empty)
static std::string cuzdanGirdi(const std::vector<std::string>& kalan, const std::string& parola, const std::string& ek, const KasaYeri& y) {
  std::string p = jsonMetin(parola), g;
  Silen pSil(p);
  size_t boy = p.size() + ek.size() + y.yol.size() * 8 + 1000;
  for (const std::string& k : kalan) boy += k.size() * 6 + 3;
  g.reserve(boy);
  g += "{\"parola\":";
  g += p;
  g += ",\"kalan\":[";
  for (size_t i = 0; i < kalan.size(); i++) g += (i ? "," : "") + jsonMetin(kalan[i]);
  g += "],\"sec\":{\"port\":\"" + std::to_string(y.kapi ? y.kapi : 7801) + "\"";
  g += ",\"keystore\":" + jsonMetin(y.yol.empty() ? std::string("?") : dar(y.yol)); // there can be no file named "?": without knowing the network no wallet is opened
  if (y.belli) g += ",\"expect-network\":" + jsonMetin(y.ag.empty() ? std::string("UNNAMED") : y.ag);
  if (y.hesap > 0) g += ",\"account\":\"" + std::to_string(y.hesap) + "\"";
  g += ek;
  g += "}}";
  return g;
}
// runs the program; its raw (English) output without the lines that ask for the password
static std::string cuzdanYap(std::string& g, DWORD& kod) {
  std::string c = calistir(jjnetKomutu(), g, kod);
  {
    bool gizli = false;
    for (const char* ad : {"parola", "words"}) {
      std::string y = jsonAlan(g, 0, ad), x = jsonCoz(y);
      Silen xSil(x), ySil(y);
      if (x.size() >= 4 && c.find(x) != std::string::npos) gizli = true;
    }
    ciktiGizli = gizli;
  }
  SecureZeroMemory(&g[0], g.size());
  std::string s;
  size_t i = 0; // lines that ask for the password are taken out of the output
  while (i < c.size()) {
    size_t j = c.find('\n', i);
    if (j == std::string::npos) j = c.size();
    std::string l = c.substr(i, j - i);
    if (!l.empty() && l.back() == '\r') l.pop_back();
    i = j + 1;
    if (l.rfind("Keystore password", 0) == 0) continue;
    s += l + "\r\n";
  }
  return s;
}
static std::string cuzdanHam(const std::vector<std::string>& kalan, const std::string& parola, DWORD& kod, const KasaYeri& y) {
  std::string g = cuzdanGirdi(kalan, parola, "", y);
  Silen gSil(g);
  return cuzdanYap(g, kod);
}
// ---- unread messages and mail: no password needed. The public key of the mailbox stands at the node (/mailbox-of); envelopes for it are found by the tags derived from that key and are only COUNTED,
// not opened. Everything is asked of the node on this computer. Marks of what was read (digest of the envelope's one-time key) are kept in jj-okunan-*.txt next to the settings; no message content is there.
static std::mutex kutuKilit;
static std::map<uint64_t, long long> kutuVar[2], kutuOkunan[2], kutuAnlik[2];
static std::wstring kutuDosya;
static std::string kutuEskiler; // mark -> day
static uint64_t kutuIz(const std::string& s) {
  uint64_t h = 1469598103934665603ull;
  for (unsigned char c : s) h = (h ^ c) * 1099511628211ull;
  return h;
}
static std::string kutuOzet(const std::string& s) {
  BYTE o[32];
  char t[25];
  if (BCryptHash(BCRYPT_SHA256_ALG_HANDLE, nullptr, 0, (PUCHAR)s.data(), (ULONG)s.size(), o, 32)) return "";
  for (int i = 0; i < 12; i++) sprintf(t + i * 2, "%02x", o[i]);
  return t;
}
static void kutuYaz() { // with the lock held
  if (kutuDosya.empty()) return;
  if (FILE* f = _wfopen(kutuDosya.c_str(), L"wb")) {
    fprintf(f, "kutu %s\n", kutuEskiler.c_str());
    for (int n = 0; n < 2; n++)
      for (const auto& o : kutuOkunan[n]) fprintf(f, "%d %016llx %lld\n", n, (unsigned long long)o.first, o.second);
    fclose(f);
  }
}
static void kutuSay() {
  for (int n = 0; n < 2; n++) {
    int y = 0;
    for (const auto& v : kutuVar[n])
      if (!kutuOkunan[n].count(v.first)) y++;
    yeniKutu[n] = y;
  }
}
static std::set<uint64_t> kutuBilinen[2]; // counted since the start, for this wallet: none of these is news again, whatever the node or the date of the computer does
static bool kutuSus[2] = {false, false};  // the box has just been read: what came while it was read stands in the room already and is no news (with the lock held)
static void kutuBasla(int n) {
  std::lock_guard<std::mutex> k(kutuKilit);
  kutuAnlik[n] = kutuVar[n];
} // reading starts: what has arrived up to now will count as read
static void kutuOkundu(int n) {
  std::lock_guard<std::mutex> k(kutuKilit);
  for (const auto& v : kutuAnlik[n]) kutuOkunan[n].insert(v);
  kutuSus[n] = true;
  kutuYaz();
  kutuSay();
  if (ana) PostMessageW(ana, WM_APP + 12, 0, n + 1); // its notice goes
}
static bool kutuGetir(const char* yol, const std::string& etiket, long long gun, std::map<uint64_t, long long>& out) {
  const std::string c = agIstek(L"GET", yolu(ham(yol + etiket)), "");
  if (c.empty() || c[0] != '[') return false;
  for (const std::string& z : jsonDizi(c)) // an envelope, or a record with the envelope in "zarf"
    if (z[0] == '{') {
      const std::string ic = jsonAlan(z, 0, "zarf"), g = jsonCoz(jsonAlan(!ic.empty() && ic[0] == '{' ? ic : z, 0, "gecici"));
      if (!g.empty()) out[kutuIz(g)] = gun;
    }
  return true;
}
// 1 a message, 2 a mail has come. With the lock held, after a count. The first count after a start, or for another wallet, is no news; nor is the one after a box was read
static int kutuArtan(bool ilk, long long enEski = 0) { // enEski: what is older than this day is no news
  int ne = 0;
  for (int n = 0; n < 2; n++) {
    for (const auto& v : kutuVar[n])
      if (kutuBilinen[n].insert(v.first).second && !ilk && v.second >= enEski && !kutuSus[n] && !kutuOkunan[n].count(v.first)) ne |= 1 << n;
    kutuSus[n] = false;
  }
  return ne;
}
static bool tarihAtladi(long long gun, ULONGLONG ms) { return std::abs(gun - (long long)(ms / 86400000)) > 1; } // more days than have gone by (sleep counts as time): the date of the computer was put right
static bool kutuSuskun() {
  std::lock_guard<std::mutex> k(kutuKilit);
  return kutuSus[0] || kutuSus[1];
}
static std::atomic<int> denemeGun{0}; // check build: the date of the computer is this many days off
static void kutuDongu() {
  std::string onceki;
  std::wstring oncekiKasa;
  long long enEski = 0;
  bool ilk = true;
  int zarf = -1, mail = -1;
  long long sonGun = 0;
  ULONGLONG gunAn = 0;
  bool tekrar = false;
  ULONGLONG hepsi = 0, son = 0;
  for (; calisiyor; Sleep(1000)) {
    std::string ad, adres;
    bool isaret;
    if (demo || !agVar || !agAdiBu(ad, isaret)) continue;
    const std::wstring kasa = cuzdanKasasi();
    if (kasa.empty()) continue;
    const bool okundu = kutuSuskun(); // count at once: the shorter the time, the less passes for read
    if (GetTickCount64() - son < 8000 && son && !okundu) continue;
    {
      std::string k = jsonDosya(kasa);
      const std::vector<std::string> l = k.empty() || k[0] != '{' ? std::vector<std::string>() : jsonDizi(jsonAlan(k, 0, "adresler"));
      if (!l.empty()) adres = jsonCoz(l[0]);
      sil(k);
    } // only an address that is plainly written there is read
    son = GetTickCount64();
    const long long gun = _time64(nullptr) / 86400 + denemeGun;
    const std::string bu = ad + "|" + adres;
    if (adres.size() != 88 && kasa == oncekiKasa && !onceki.compare(0, ad.size() + 1, ad + "|") && GetFileAttributesW(kasa.c_str()) != INVALID_FILE_ATTRIBUTES) {
      gunluk("kutu: cuzdan okunamadi");
      continue;
    } // it could not be read just now: it is still the same wallet
    if (bu != onceki) {
      onceki = bu;
      oncekiKasa = kasa;
      enEski = gun - 1; // on a computer that never saw this box, what the node still gets from the days before is no news
      ilk = true;
      zarf = mail = -1;
      hepsi = 0;
      std::lock_guard<std::mutex> k(kutuKilit);
      for (int n = 0; n < 2; n++) {
        kutuVar[n].clear();
        kutuOkunan[n].clear();
        kutuAnlik[n].clear();
        kutuBilinen[n].clear();
        kutuSus[n] = false;
      }
      PostMessageW(ana, WM_APP + 12, 0, 3); // what was said was about the other wallet
      kutuEskiler.clear();
      kutuDosya.clear();
      kutuSay();
      const std::wstring ay = ayarYolu();
      if (adres.size() == 88 && !ay.empty()) {
        kutuDosya = ay.substr(0, ay.find_last_of(L'\\')) + L"\\jj-okunan-" + genis(kutuOzet(bu).substr(0, 8)) + L".txt";
        if (FILE* f = _wfopen(kutuDosya.c_str(), L"rb")) {
          enEski = 0;
          char t[600];
          while (fgets(t, sizeof t, f)) {
            int n;
            unsigned long long iz;
            long long g;
            if (!strncmp(t, "kutu ", 5)) {
              kutuEskiler = t + 5;
              while (!kutuEskiler.empty() && kutuEskiler.back() < ' ') kutuEskiler.pop_back();
            } else if (sscanf(t, "%d %llx %lld", &n, &iz, &g) == 3 && (n == 0 || n == 1)) kutuOkunan[n][iz] = g;
          }
          fclose(f);
        }
      }
    }
    if (adres.size() != 88) continue;
    if (sonGun && tarihAtladi(gun - sonGun, GetTickCount64() - gunAn)) { // other days are looked at now, and what is there is not new
      ilk = true;
      gunluk("kutu: tarih atladi");
    }
    enEski = std::min(enEski, gun - 1); // the day of the first look may lie ahead, and the date be put right before the first count has ended
    const bool tam = !hepsi || gun != sonGun || GetTickCount64() - hepsi > 600000;
    if (!tam && !tekrar && !okundu && zarf == agZarf && mail == agMail) continue;
    const int z = agZarf, m = agMail;
    const std::string b = agIstek(L"GET", L"/mailbox-of/" + yolu(ham(adres)), "");
    const size_t kok = b.find('{');
    if (kok == std::string::npos) {
      tekrar = true;
      continue;
    }
    const std::string g = jsonCoz(jsonAlan(b, kok, "govde")), kutu = !jsonDogru(g) ? "" : jsonCoz(jsonAlan(g, 0, "kutu"));
    if (kutu.size() != 88) { // no mailbox yet, or this node does not have it yet: the first count of envelopes is still to come. Looked at again soon, so that what comes after it is news
      tekrar = true;
      std::lock_guard<std::mutex> k(kutuKilit);
      kutuSus[0] = kutuSus[1] = false;
      continue;
    }
    std::string eskiler;
    {
      std::lock_guard<std::mutex> k(kutuKilit);
      eskiler = kutuEskiler;
      if (eskiler.compare(0, 88, kutu)) {
        eskiler = kutu + (eskiler.empty() ? "" : " " + eskiler.substr(0, 88));
        kutuEskiler = eskiler;
        kutuYaz();
      }
    } // the present mailbox and the one before (the key changes every 30 days)
    std::map<uint64_t, long long> yz, ym;
    bool oldu = true;
    for (size_t i = 0; i + 88 <= eskiler.size() && oldu; i += 89) {
      const std::string a = eskiler.substr(i, 88);
      for (long long d = gun; oldu && d >= gun - (tam ? 7 : 1); d--)
        oldu = kutuGetir("/envelope/", kutuOzet("jj-mesaj|" + a + "|" + std::to_string(d)), d, yz);
      for (long long d = gun; oldu && d >= gun - (tam ? 30 : 1); d--)
        oldu = kutuGetir("/mail/", kutuOzet("jj-mail-day|" + a + "|" + std::to_string(d)), d, ym);
      if (oldu) oldu = kutuGetir("/mail/", kutuOzet("jj-mail|" + a), gun, ym);
    }
    tekrar = !oldu;
    if (!oldu) continue;
    zarf = z;
    mail = m;
    sonGun = gun;
    gunAn = GetTickCount64();
    if (tam) hepsi = GetTickCount64();
    std::lock_guard<std::mutex> k(kutuKilit);
    std::map<uint64_t, long long>* yeni[2] = {&yz, &ym};
    for (int n = 0; n < 2; n++) {
      if (tam) kutuVar[n].swap(*yeni[n]);
      else kutuVar[n].insert(yeni[n]->begin(), yeni[n]->end());
      if (tam)
        for (auto it = kutuOkunan[n].begin(); it != kutuOkunan[n].end();) {
          if (!kutuVar[n].count(it->first) && it->second < gun - 40) it = kutuOkunan[n].erase(it);
          else ++it;
        }
    }
    const int e0 = yeniKutu[0], e1 = yeniKutu[1];
    kutuSay();
    if (const int ne = kutuArtan(ilk, enEski)) {
      gunluk("kutu: artti %d", ne);
      PostMessageW(ana, WM_APP + 12, ne, 0);
    }
    ilk = false;
    if (e0 != yeniKutu[0] || e1 != yeniKutu[1]) kayit(D("kutu: okunmamis %d mesaj, %d mail"), yeniKutu[0].load(), yeniKutu[1].load());
  }
}
// ---- high network fee: if the node wants more than 0.01 JJ the wallet does not do the work and says the fee. The user is asked (ucretSor; the answer is no unless they say yes);
// after a yes the same work is asked for again with that fee (sec.fee). If the fee rises again meanwhile, they are asked again.
static bool ucretSor(HWND sahip, int renk, const std::wstring& ucret, const std::wstring& ne);
static bool ucretIstegi(const std::string& c, std::string& sec) { // sec: the fee as the wallet takes it (0.05). The same digits are shown and accepted: there is no second reading
  std::vector<std::string> y;
  if (!kalipTut(hataSatiri(c).c_str(), "the node asks for a network fee of * JJ, *add --fee *", y)) return false;
  sec.clear();
  int nokta = 0;
  for (char h : y[2]) {
    if (h == '.' && !sec.empty() && !nokta) nokta = 1;
    else if (!isdigit((unsigned char)h)) break;
    sec += h;
  }
  return !sec.empty() && sec.size() <= 20 && sec.back() != '.' && sec == y[0];
}
static std::string cuzdanUcretli(std::string g, DWORD& kod, const std::function<bool(const std::wstring&)>& sor) { // g: the record of cuzdanGirdi
  std::string taban = g.substr(0, g.size() - 2), c, sec; // without the "}}" at the end: the fee is added at the end of the object "sec"
  Silen tSil(taban), gSil(g);
  for (int k = 0;; k++) {
    c = cuzdanYap(g, kod);
    if (!kod || k == 4 || !ucretIstegi(c, sec)) break;
    const bool evet = sor(genis(sec));
    gunluk("cuzdan: dugum %s JJ ag ucreti istiyor, kullanici %s", sec.c_str(), evet ? "kabul etti" : "kabul etmedi");
    if (!evet) break;
    g.reserve(taban.size() + 100);
    g = taban;
    g += ",\"fee\":" + jsonMetin(sec) + "}}";
  }
  return c;
}
// Money that is on its way: a payment (1) or a name that is handed over (2). The purchase of a name has isimSuruyor
static std::atomic<int> paraYolda{0};
struct ParaYolda {
  const bool var;
  explicit ParaYolda(int ne) : var(ne != 0) {
    if (var) paraYolda = ne;
  }
  ~ParaYolda() {
    if (var) paraYolda = 0;
  }
};
static std::wstring adresKisa(const std::string& a) {
  std::wstring w = genis(a);
  if (w.size() == 62 && w.rfind(L"jj1", 0) == 0) return w.substr(0, 12) + L"\u2026" + w.substr(56);
  return w;
}
static std::wstring isimYaz(std::string a) {
  if (a.size() > 3 && a.compare(a.size() - 3, 3, ".jj") == 0) a.resize(a.size() - 3);
  return genis(a) + L".jj";
}
static std::wstring ucretIsi(const std::vector<std::string>& k) { // what the fee is for
  if (k[0] == "send" && k.size() > 2) return genis(k[2]) + D(L" JJ gönderilecek\nAlıcı: ") + adresKisa(k[1]);
  if (k[0] == "name-register" && k.size() > 1) return isimYaz(k[1]) + D(L" ismi alınacak");
  if (k[0] == "name-transfer" && k.size() > 2) return isimYaz(k[1]) + D(L" devredilecek\nYeni sahibi: ") + adresKisa(k[2]);
  return D(L"Cüzdan işlemi");
}
// what goes to the screen: known lines in Turkish, unknown ones only to the log
static bool paraIsi(const char* k);
static std::string
cuzdanKomutu(const std::vector<std::string>& kalan, const std::string& parola, DWORD& kod,
             const std::string& ek, const KasaYeri& yer) { // ek: the approved fee; for approved work the fee is not asked again, and if it has risen the work stops
  if (paraIsi(kalan[0].c_str()) && ek.empty()) {
    kod = 1;
    return D("HATA: Bu iş onaysız yapılamaz. Hiçbir şey gönderilmedi.");
  }
  const bool okuma = kalan[0] == "msg-read" || kalan[0] == "mail-read"; // asked for as data: a text of somebody else can then not look like another message
  const int kutu = yer.hesap ? -1 : kalan[0] == "msg-read" ? 0 : kalan[0] == "mail-read" ? 1 : -1;
  if (kutu >= 0) kutuBasla(kutu);
  struct Son {
    int k;
    DWORD& kod;
    ~Son() {
      if (k >= 0 && !kod) kutuOkundu(k);
    }
  } son{kutu, kod};
  const ParaYolda yolda(kalan[0] == "send" ? 1 : kalan[0] == "name-transfer" ? 2 : 0);
  std::string c = cuzdanUcretli(cuzdanGirdi(kalan, parola, okuma ? ek + ",\"as\":\"json\"" : ek, yer), kod,
                                [&](const std::wstring& u) { return ek.empty() && ucretSor(ozPencere, ozRenk, u, ucretIsi(kalan)); });
  return turkceCikti(kalan[0], c, kod);
}
// makes a wallet from a file with the 24 words; if kasa is not empty, there instead of the usual place
static std::string kasaGeriYukle(const std::wstring& dosya, const std::string& parola, const KasaYeri& yer, DWORD& kod) {
  std::string g = cuzdanGirdi({"restore"}, parola, ",\"file\":" + jsonMetin(dar(dosya)) + (yer.ag.empty() ? "" : ",\"network\":" + jsonMetin(yer.ag)), yer);
  Silen gSil(g);
  const std::string c = cuzdanYap(g, kod);
  return turkceCikti("restore", c, kod);
}
// new wallet: the wallet program makes the 24 words (they come through a pipe and are written to no log or file); the wallet is made only after some of the words were asked back
static std::string yeniKelimeler(const KasaYeri& yer) {
  DWORD kod = 0;
  std::string g = cuzdanGirdi({"words"}, "", "", yer);
  Silen gSil(g);
  std::string c = calistir(jjnetKomutu(), g, kod);
  while (!c.empty() && isspace((unsigned char)c.back())) c.pop_back();
  int n = 1;
  for (char x : c) {
    if (x == ' ') n++;
    else if (x < 'a' || x > 'z') n = 100;
  }
  if (kod || n != 24) {
    sil(c);
    return "";
  }
  return c;
}
static std::string kasaYeni(const std::string& kelimeler, const std::string& parola, const KasaYeri& yer, DWORD& kod) {
  std::string g = cuzdanGirdi({"create"}, parola, yer.ag.empty() ? "" : ",\"network\":" + jsonMetin(yer.ag), yer), s = jsonMetin(kelimeler);
  Silen gSil(g), sSil(s);
  g.pop_back();
  std::string t;
  Silen tSil(t);
  t.reserve(g.size() + s.size() + 20);
  t = g;
  t += ",\"words\":";
  t += s;
  t += "}";
  const std::string c = cuzdanYap(t, kod);
  return turkceCikti("create", c, kod);
}
static void alanGenis(HWND h, std::wstring& w) { // the letters of a field, with no copy left behind
  const int n = GetWindowTextLengthW(h);
  w.assign((size_t)n + 1, 0);
  GetWindowTextW(h, &w[0], n + 1);
  w.resize(n);
}
static std::string alanOku(HWND h) {
  std::wstring w;
  Silen wSil(w);
  alanGenis(h, w);
  return dar(w);
}
// which account: the number in the box while the window is open (0 = first account); after that the last one chosen
static int hesapNo() { // asked by every thread; the box answers only to its own. For another thread the question would wait for this one, which may be waiting for that thread
  if (ozHesap && GetCurrentThreadId() == anaIs) {
    int n = atoi(alanOku(ozHesap).c_str());
    seciliHesap = std::clamp(n, 0, 99);
  }
  return seciliHesap;
}
static std::wstring hesapAdi(int n) { return n ? D(L"Hesap ") + std::to_wstring(n) : std::wstring(D(L"Ana hesap")); } // the first account has no number for its user
static std::wstring hesapSoz(int n) { return n ? hesapAdi(n) : std::wstring(D(L"ana hesap")); } // the same inside a sentence
static std::wstring saatDakika(long long ms);
static std::string agIstek(const wchar_t* yontem, const std::wstring& yol, const std::string& govde);
static std::string kapiAnahtari(int kapi);
static const wchar_t* odaAlanEtiketi(int i);
static void odaDurum(const std::wstring& y);
static void odaSonucYaz(const std::wstring& y);
static void odaSonuc(const std::string& komut, const std::string& c, DWORD kod, const KasaYeri& yer, bool arkadan = false, bool dendi = false);
static void odaBitti(int no, const std::string& komut, const std::string& c, DWORD kod, const KasaYeri& yer);
// Work that sends out JJ or a name (send, buy a name, hand over a name): the full terms are shown and the amount (for a name, the name) is typed again (onayAl). If the jjnet next to us does not know "resolve" and "fee-exact"
// (onayHazirla looks) none of it is done: only with them is it certain that the address and fee shown are the ones signed.
static bool paraIsi(const char* k) { return k && (!strcmp(k, "send") || !strcmp(k, "name-register") || !strcmp(k, "name-transfer")); }
struct Onay {
  std::wstring ust, baslik, etiket, buyuk, isim, adres, ucret, ag, uyari, sor;
  std::string komut, beklenen, kural;
  KasaYeri yer; // the confirmed work is done there and nowhere else
  long long birim = 0, ucretBirim = 0;
};
static long long miktarOku(const std::string& y);
static std::string miktarYaz(long long b, char ayrac);
static bool onayHazirla(std::vector<std::string>& kalan, Onay& o, std::wstring& hata);
static bool onayGecerli(const Onay& o);
static bool onaySor(HWND sahip, int renk, const Onay& o);
// reads the terms from the node, asks, and after a yes looks whether they have changed. The recipient in kalan becomes the full address, the amount an exact number: what is signed is what was shown.
// site: its name if a site asks for the payment (shown in the confirm window); sahip: the window locked while the confirm window is open
// yer: read by the caller when the work began; it does the work there after the yes, and reads nothing anew
static bool onayAl(std::vector<std::string>& kalan, std::string& ek, std::wstring& hata, HWND sahip, int renk, const KasaYeri& yer, const std::wstring& site = L"") {
  Onay o;
  o.yer = yer;
  bool oldu = false;
  arkada([&] { oldu = onayHazirla(kalan, o, hata); });
  if (!oldu) return false;
  if (o.ucretBirim > 1000000) // above 0.01 JJ, ten times the usual one: said on its own, in place of the general warning
    o.uyari = D(L"DİKKAT: ağ ücreti alışılandan çok yüksek. Olağan ücret 0,001 JJ; düğüm ") + genis(miktarYaz(o.ucretBirim, ondalik())) +
              D(L" JJ istiyor. Bu ücret de geri gelmez.");
  if (!site.empty()) {
    o.baslik = D(L"Bir siteye ödüyorsun");
    o.uyari = (o.ucretBirim > 1000000 ? o.uyari + L" " : L"") + D(L"Bu ödemeyi ") + site + D(L" sitesi istiyor. Gönderilen JJ geri alınamaz; miktara ve adrese iyi bak.");
  }
  if (!onaySor(sahip, renk, o)) {
    hata = D(L"Vazgeçildi. Hiçbir şey gönderilmedi.");
    return false;
  }
  arkada([&] { oldu = onayGecerli(o); });
  if (!oldu) {
    hata = D(L"HATA: Sen onaylarken ağın kuralı, ücreti ya da seçili hesap değişti. Hiçbir şey gönderilmedi; yeniden dene.");
    return false;
  }
  ek = ",\"fee-exact\":\"" + miktarYaz(o.ucretBirim, '.') + "\"";
  return true;
}
// ---- mining tab: switches the mining of the node on this computer on and off (POST /mine of the node). Starting takes two steps: first what will happen is said, then a clear yes.
static std::wstring baskaKazan();
static bool kazmaEvet = false;
static std::string kazmaAdres;
static KasaYeri kazmaYer; // whose address that is, and the node that will mine
static bool kazmaBak();
static void odaYerlesim();
static void odaYenile();
static const wchar_t* anaDugmeYazisi();
static bool kazmaSekmesi(const char* k) { return k && !strcmp(k, "#kazma"); }
static void takasAc();
static bool takasDurdurur();
static bool isDurdurur(const AgSecenek* ag);
static const wchar_t* kapanmaz();
static std::wstring takasNotu();
static bool takasSekmesi(const char* k) { return k && !strcmp(k, "#takas"); }
static const wchar_t* kazmaDugme() { return agMaden == 1 ? D(L"Kazmayı durdur") : kazmaEvet ? D(L"Evet, başla") : D(L"Kazmaya başla"); }
static const wchar_t* kaziyorNotu() {
  static std::wstring y;
  const int hz = agHiz;
  y = agBekler ? D(L"Kazma açık, şu an bekliyor: fare ve klavye bir dakika durunca kazar.")
      : hz > 0 ? D(L"Bu bilgisayar şu an kazıyor: saniyede ") + std::to_wstring(hz) + D(L" deneme.")
               : D(L"Bu bilgisayar şu an kazıyor.");
  return y.c_str();
}
static const wchar_t* kazmaNotu() {
  return !agVar         ? D(L"Düğüm cevap vermiyor.")
         : agMaden < 0  ? D(L"Bu düğümün sürümü kazmayı buradan açıp kapatamıyor; yenisi gerekiyor.")
         : agMaden == 1 ? kaziyorNotu()
         : kazmaEvet    ? D(L"Vazgeçmek için başka bir sekmeye geç.")
                        : D(L"Bu bilgisayar şu an kazmıyor.");
}
// what is said yes to: the account whose address it is, and the network
static std::wstring kazmaSarti() {
  return D(L"Bulunan her bloğun JJ'si ") + hesapSoz(kazmaYer.hesap) + D(L" cüzdanına yazılır (") + genis(kazmaAdres.substr(0, 9)) + D(L"…") +
         genis(kazmaAdres.substr(kazmaAdres.size() - 6)) + D(L").\n") + agYazi(kazmaYer) +
         D(L"\nİşlemci çalışır: bilgisayar ısınır, daha çok elektrik harcar. Diğer işlerine öncelik verilir.\nSen durdurana kadar sürer; düğüm yeniden açılınca da devam eder.");
}
static void kazmaBas() {
  if (!agVar || agMaden < 0) {
    odaDurum(kazmaNotu());
    return;
  }
  const bool ac = agMaden != 1;
  DWORD kod = 0;
  if (ac && !kazmaEvet) {
    kazmaYer = simdikiKasa();
    if (kasasiYok(kazmaYer)) { // first a wallet is made for the reward to go to, whoever mines
      kasaPenceresiAc();
      return;
    }
  }
  if (ac)
    if (const std::wstring o = baskaKazan(); !o.empty()) {
      odaDurum(D(L"HATA: Bu bilgisayar şu an ") + o + D(L" ağında kazıyor. Aynı anda iki ağda kazılmaz; önce orayı durdur."));
      return;
    }
  if (ac && !kazmaEvet) {
    const int no = odaNo;
    std::string adres = cuzdanKomutu({"address", std::to_string(kazmaYer.hesap)}, "", kod, "", kazmaYer);
    if (no != odaNo) return;
    while (!adres.empty() && isspace((unsigned char)adres.back())) adres.pop_back();
    kazmaAdres = adres;
    if (kod || !jj1Dogru(kazmaAdres)) {
      odaDurum(D(L"HATA: cüzdan adresi okunamadı. Bu bilgisayarda bir cüzdan olmalı."));
      return;
    }
    kazmaEvet = true;
    odaYerlesim();
    odaDurum(kazmaSarti());
    return;
  }
  kazmaEvet = false;
  if (ac && !(simdikiKasa() == kazmaYer)) {
    odaYerlesim();
    odaDurum(D(L"HATA: Bu sırada ağ ya da hesap değişti. Kazma başlamadı; yeniden dene."));
    return;
  }
  const int kapi = ac ? kazmaYer.kapi : agKapi, no = odaNo;
  std::string a = kapiAnahtari(kapi);
  if (no != odaNo) return; // the key file took its time and the room was left: nothing is switched for it
  if (a.empty()) {
    odaYerlesim();
    odaDurum(D(L"HATA: düğümün anahtar dosyası bulunamadı. Düğüm bu bilgisayarda çalışıyor olmalı."));
    return;
  }
  std::string c =
      kapiIstek(kapi, L"POST", L"/mine",
              "{\"anahtar\":" + jsonMetin(a) + ",\"on\":" + (ac ? "true,\"reward\":" + jsonMetin(kazmaAdres) : std::string("false")) + "}");
  const bool oldu = !c.empty() && c[0] == '{' && jsonAlan(c, 0, "mining") == (ac ? "true" : "false");
  if (oldu) agMaden = ac ? 1 : 0;
  kayit("kazma: %s, %s", ac ? D("baslat") : D("durdur"), oldu ? D("oldu") : D("olmadi"));
  if (no != odaNo) return;
  kazmaBak();
  odaYerlesim();
  odaDurum(oldu        ? (ac ? D(L"Kazma başladı. Bulduğun bloklar solda görünür.") : D(L"Kazma durdu."))
           : c.empty() ? D(L"HATA: düğüm cevap vermedi, bir şey değişmedi.")
                       : D(L"HATA: düğüm bunu kabul etmedi, bir şey değişmedi."));
}
// how many threads mine, and only while the computer is idle or not: can be changed while mining is on or off and holds at once; it neither starts nor stops mining ("on" is not sent)
static void minerSor() {
  const std::string a = kapiAnahtari(agKapi);
  if (a.empty()) {
    agCekirdekVar = 0;
    return;
  }
  const std::string c = agIstek(L"POST", L"/miner", "{\"anahtar\":" + jsonMetin(a) + "}");
  minerOku(c, !c.empty() && c[0] == '{' ? 0 : std::string::npos);
}
static void kazmaAyar(int cekirdek, int bosta) {
  if (!agVar || agCekirdekVar <= 0) return;
  cekirdek = std::clamp(cekirdek, 1, agCekirdekVar.load());
  if (cekirdek == agCekirdek && bosta == agBosta) return;
  const int no = odaNo;
  const std::string a = kapiAnahtari(agKapi);
  if (no != odaNo) return;
  if (a.empty()) {
    odaDurum(D(L"HATA: düğümün anahtar dosyası bulunamadı. Düğüm bu bilgisayarda çalışıyor olmalı."));
    return;
  }
  const std::string c =
      agIstek(L"POST", L"/mine",
              "{\"anahtar\":" + jsonMetin(a) + (cekirdek != agCekirdek ? ",\"threads\":" + std::to_string(cekirdek) : std::string()) +
                  (bosta != agBosta ? std::string(",\"onlyIdle\":") + (bosta ? "true" : "false") : std::string()) + "}");
  const bool oldu = !c.empty() && c[0] == '{' && !jsonAlan(c, 0, "miner").empty();
  if (oldu) minerOku(c, 0);
  kayit("kazma ayari: %d cekirdek, bosta %d, %s", cekirdek, bosta, oldu ? D("oldu") : D("olmadi"));
  if (no != odaNo) return;
  odaDurum(oldu                                          ? L""
           : c.empty()                                   ? D(L"HATA: düğüm cevap vermedi, bir şey değişmedi.")
           : c.find("idle-unknown") != std::string::npos ? D(L"HATA: bu bilgisayar ne zaman boşta olduğunu söylemiyor, bir şey değişmedi.")
                                                         : D(L"HATA: düğüm bunu kabul etmedi, bir şey değişmedi."));
}
// "Sayfa yaz": makes the page here from title and text (Turkish footer, lang="tr") and publishes it from a temporary file with site-publish. The wallet program's own page-write makes an English page.
static std::string htmlKac(const std::string& m) {
  std::string o;
  for (char c : m) {
    if (c == '&') o += "&amp;";
    else if (c == '<') o += "&lt;";
    else if (c == '>') o += "&gt;";
    else if (c == '"') o += "&quot;";
    else o += c;
  }
  return o;
}
static std::string sayfaYayinla(const std::string& baslik, const std::string& yazi, const std::string& parola, DWORD& kod, const KasaYeri& yer) {
  std::string ad, hesap = "(account " + std::to_string(yer.hesap) + ")";
  DWORD k2;
  {
    std::string l = cuzdanHam({"names"}, "", k2, yer);
    size_t i = 0;
    while (!k2 && ad.empty() && i < l.size()) {
      size_t j = l.find('\n', i);
      if (j == std::string::npos) j = l.size();
      std::string s = l.substr(i, j - i);
      i = j + 1;
      size_t b = s.find("  ");
      if (b != std::string::npos && s.compare(b + 2, hesap.size(), hesap) == 0) ad = s.substr(0, b);
    }
  }
  if (ad.empty()) {
    ad = cuzdanHam({"address", std::to_string(yer.hesap)}, "", k2, yer);
    while (!ad.empty() && isspace((unsigned char)ad.back())) ad.pop_back();
    ad = !k2 && ad.size() > 20 ? ad.substr(0, 10) + "…" + ad.substr(ad.size() - 6) : "";
  }
  std::string p;
  {
    size_t i = 0;
    while (i < yazi.size()) {
      size_t j = yazi.find('\n', i);
      if (j == std::string::npos) j = yazi.size();
      size_t a = i, b = j;
      i = j + 1;
      while (a < b && isspace((unsigned char)yazi[a])) a++;
      while (b > a && isspace((unsigned char)yazi[b - 1])) b--;
      if (b > a) p += "  <p>" + htmlKac(yazi.substr(a, b - a)) + "</p>\n";
    }
  }
  const std::string b = htmlKac(baslik);
  std::string h =
      std::string("<!doctype html>\n<html lang=\"") + (ingilizce ? "en" : "tr") +
      "\">\n<meta charset=\"utf-8\">\n<meta name=\"viewport\" content=\"width=device-width,initial-scale=1\">\n<title>" + b +
      "</title>\n<style>\n"
      "  html, body { margin: 0; min-height: 100%; background: #1A0D2E; color: #e9e4f5; font: 18px/1.7 system-ui, \"Segoe UI\", sans-serif; }\n  main { max-width: 44rem; margin: 0 auto; padding: 14vh 1.5rem 4rem; }\n"
      "  h1 { font-weight: 300; font-size: clamp(2rem, 5vw, 3.2rem); line-height: 1.15; margin: 0 0 1.4rem; }\n  p { margin: 0 0 1.1rem; color: #d7d0e6; }\n  .cizgi { display: grid; grid-template-columns: repeat(4, 1fr); margin: 0 0 2.2rem; }\n  .cizgi i { height: 2px; }\n"
      "  footer { margin-top: 3rem; color: #8d86a0; font-size: .85rem; }\n</style>\n<main>\n  <div class=\"cizgi\"><i style=\"background:#D97706\"></i><i style=\"background:#0D9488\"></i><i style=\"background:#16A34A\"></i><i style=\"background:#7C3AED\"></i></div>\n"
      "  <h1>" +
      b + "</h1>\n" + p + "  <footer>" + (ad.empty() ? "" : htmlKac(ad) + " · ") + D("Bu sayfa bir sunucuda değil, JJ ağındaki düğümlerde duruyor") +
      "</footer>\n</main>\n</html>\n";
  wchar_t kl[MAX_PATH] = L"", yol[MAX_PATH] = L"";
  kod = 999;
  GetTempPathW(MAX_PATH, kl);
  if (!GetTempFileNameW(kl, L"jjs", 0, yol)) return D("HATA: Geçici dosya açılamadı.");
  FILE* f = _wfopen(yol, L"wb");
  bool yazildi = f && fwrite(h.data(), 1, h.size(), f) == h.size();
  if (f) fclose(f);
  std::string c = yazildi ? cuzdanKomutu({"site-publish", dar(yol)}, parola, kod, "", yer) : D("HATA: Geçici dosya yazılamadı.");
  DeleteFileW(yol);
  return c;
}
static std::atomic<bool> isimSuruyor{false};
static std::mutex isimKilit;
static std::string isimSonuc, isimAdi; // isimAdi: the name that is being bought
// A name that was bought or handed over is in the list of names only after the next block, or the one after it: until then the list is read again with every new block, five times at most.
// This belongs to the name and not to a window: whoever leaves the room and comes back still sees it come. Only the thread of the windows touches it
struct OdaYine {
  std::string ad, eski; // its line in the list before, if there was one: a name that is bought again gets a longer time
  bool gider;           // it was handed over: its line goes
  int kac;              // how often the list may still be read for it
};
static std::vector<OdaYine> odaYine;
static std::string isimSade(const std::string& t);
static OdaYine isimBiten; // the name whose purchase has ended (isimKilit)
static std::string odaIsimListe; // the names as the wallet said them last
static std::string isimSatiri(const std::string& liste, const std::string& ad) {
  for (size_t a = 0; a < liste.size();) {
    size_t j = liste.find('\n', a);
    if (j == std::string::npos) j = liste.size();
    if (!liste.compare(a, ad.size() + 4, ad + ".jj ")) return liste.substr(a, j - a);
    a = j + 1;
  }
  return "";
}
static int isimGunu(const std::string& satir) { // how many days the name has left; -1: the line does not say it
  const size_t j = satir.find(" days left");
  if (j == std::string::npos) return -1;
  size_t i = j;
  while (i && isdigit((unsigned char)satir[i - 1])) i--;
  return j - i > 0 && j - i < 7 ? atoi(satir.c_str() + i) : -1;
}
static void odaYineEkle(const OdaYine& y) {
  odaYine.erase(std::remove_if(odaYine.begin(), odaYine.end(), [&](const OdaYine& o) { return o.ad == y.ad; }), odaYine.end());
  odaYine.push_back(y);
}
static void odaYineBak(const std::string& liste) { // the list was read: what came or went is not waited for any more
  odaIsimListe = liste;
  odaYine.erase(std::remove_if(odaYine.begin(), odaYine.end(),
                               [&](const OdaYine& o) {
                                 const std::string s = isimSatiri(liste, o.ad);
                                 return o.gider ? s.empty() : !s.empty() && (o.eski.empty() || isimGunu(s) > isimGunu(o.eski)); // a line without its days, or with one less, is the old one
                               }),
                odaYine.end());
}
static DWORD isimKod = 0;
static std::wstring baskaKazan();
// Whose name it is, the node says. So a message or mail to a name goes in two steps: the full address is shown and the password asked for only then; what goes out goes to the address shown.
// true: kime is that address (or was one from the start). Counts as long as the sentence stands on the screen, for this name and this place
static std::wstring yerKoy(std::wstring s, const std::wstring& v);
static bool aliciBul(const std::string& kime, const KasaYeri& yer, std::string& adres, std::string& neden);
struct KimeBag {
  std::string yazilan, adres;
  KasaYeri yer;
  std::wstring soz;
};
static KimeBag kimeBag;
static const std::wstring& odaDurumBu();
static bool kimeBagTutar(const std::string& yazilan, const KasaYeri& yer) { // the address of this name stands on the screen, for this place
  return !kimeBag.soz.empty() && kimeBag.yazilan == yazilan && kimeBag.yer == yer && odaDurumBu() == kimeBag.soz;
}
static std::wstring kimeSoz(const std::string& yazilan, const std::string& adres, const KasaYeri& yer) {
  return yerKoy(D(L"{1} şu adres:\n"), genis(yazilan)) + genis(adres) + L"\n" + agYazi(yer) + D(L"\nAlıcının sana verdiği adresle karşılaştır. Aynıysa kasa parolanı yaz ve düğmeye bir daha bas.");
}
static bool kimeBagla(std::string& kime, const KasaYeri& yer) {
  const std::string yazilan = kucukYaz(kime);
  if (yazilan.rfind("jj1", 0) == 0) return true; // the user typed the address itself
  if (kimeBagTutar(yazilan, yer)) {
    if (!GetWindowTextLengthW(ozParola)) {
      SetFocus(ozParola);
      return false;
    }
    kime = kimeBag.adres;
    kimeBag = KimeBag{};
    return true;
  }
  SetWindowTextW(ozParola, L"");
  odaDurum(D(L"Alıcının adresi soruluyor…"));
  KimeBag b;
  b.yazilan = yazilan;
  b.yer = yer;
  std::string neden;
  bool oldu = false;
  const int no = odaNo;
  arkada([&] { oldu = aliciBul(yazilan, yer, b.adres, neden); });
  if (no != odaNo) return false; // the room was left: nothing was shown, so nothing is agreed to
  if (!oldu) {
    kimeBag = KimeBag{};
    odaDurum(L"HATA: " + genis(neden));
    return false;
  }
  b.soz = kimeSoz(yazilan, b.adres, yer);
  kimeBag = b;
  odaDurum(b.soz);
  if (ozParola) SetFocus(ozParola);
  return false;
}
// Where the password that is typed in this window goes: the place stands below the field. While the field is empty it follows the picture's choice; from the first letter on
// it stays, and a press does the work there or, if another place is chosen by now, does nothing and asks for the password again
static KasaYeri parolaYer;
static bool parolaDolu = false;
static std::wstring parolaYeriYazi() { // the sentence below the field
  if (!parolaDolu) parolaYer = simdikiKasa();
  return agYazi(parolaYer);
}
static void parolaYazildi() { // the field has changed
  const bool dolu = ozParola && GetWindowTextLengthW(ozParola);
  if (dolu && !parolaDolu && !(simdikiKasa() == parolaYer)) {
    parolaYer = simdikiKasa();
    odaYenile();
  }
  parolaDolu = dolu;
}
static bool parolaYerDegisti() {
  if (simdikiKasa() == parolaYer) return false;
  const bool yazili = parolaDolu;
  parolaYer = simdikiKasa();
  if (!yazili) { // nothing was agreed to yet: the sentence is brought up to date, and the press asks for the password as always
    odaYenile();
    return false;
  }
  SetWindowTextW(ozParola, L"");
  odaDurum(D(L"HATA: Bu sırada ağ ya da hesap değişti. Hiçbir şey yapılmadı. Parolanın altındaki yeni haline bak, sonra yeniden dene."));
  return true;
}
// A message or mail has gone: its text leaves the fields, the recipient stays. Only what was sent goes. Keys are dropped while the wallet works (beklerkenCiz), so nothing
// is typed meanwhile; the comparison is a guard for a text that has come into the field in another way
static void gidenSil(const std::vector<std::string>& giden) { // command, recipient, the fields after it
  for (size_t k = 1; k + 1 < giden.size() && k < 3; k++)
    if (ozAlan[k] && alanOku(ozAlan[k]) == giden[k + 1]) SetWindowTextW(ozAlan[k], L"");
}
static int odaIste = 0, odaIsteNo = 0; // a job has the password it needs, and in which room (odaNo) it began: the field there is empty because of that, and nothing is asked for
static int isteBasla() { // gives back what isteBitti puts there again
  odaIste++;
  return std::exchange(odaIsteNo, odaNo);
}
static void isteBitti(int once) {
  odaIste--;
  odaIsteNo = once;
  if (ozPencere) PostMessageW(ozPencere, WM_COMMAND, MAKEWPARAM(O_ALAN, EN_CHANGE), 0); // the room looks again at what is missing
}
struct Iste {
  const int once = isteBasla();
  Iste() = default;
  ~Iste() { isteBitti(once); }
  Iste(const Iste&) = delete;
};
static bool odaIste_() { return odaIste && odaIsteNo == odaNo; } // the room that is open works
static const wchar_t* isimSuruyorSozu() { return D(L"Bir isim zaten alınıyor; bitince burada yazar."); }
#ifdef JJ_DENETIM
static std::function<std::wstring()> denemeKlasor; // check build: in place of the dialog in which a folder is chosen
#endif
// It is not known whether a message or a mail has gone: the list of what was paid ("Hareketler") would not show it
static std::string gonderiSozu(const std::string& c) {
  for (const char* b : {D("Düğüm bunu aldıktan sonra cevap vermedi. Gidip gitmediği bilinmiyor; yeniden denemeden önce Hareketler'e bak."),
                        D("Cüzdan programı bitmedi ve durduruldu. Bir şeyin gönderilip gönderilmediği bilinmiyor; yeniden denemeden önce Hareketler'e bak.")})
    if (c.find(b) != std::string::npos) return D("HATA: Gidip gitmediği bilinmiyor. Yeniden gönderirsen karşı tarafa iki kez ulaşabilir.");
  return c;
}
static void ozCalistir(int i) {
  if (kazmaSekmesi(OZELLIK[ozRenk].komut[i])) {
    kazmaBas();
    return;
  }
  const Ozellik& o = OZELLIK[ozRenk];
  if (o.parola[i] && parolaYerDegisti()) return;
  const KasaYeri yer = o.parola[i] ? parolaYer : simdikiKasa(); // a folder to choose, terms to confirm: whatever comes in between, the work is done there
  if (strcmp(o.komut[i], "#ac") && kasasiYok(yer)) {
    kasaPenceresiAc();
    return;
  }
  if (takasSekmesi(OZELLIK[ozRenk].komut[i])) {
    takasAc();
    return;
  }
  std::string komut = o.komut[i];
  DWORD kod = 0;
  const int no = odaNo;
  if (komut == "#ac") { // open the site in the browser: every site has its own address (by name if one was typed, otherwise by the wallet's address)
    std::string ad = alanOku(ozAlan[0]);
    if (ad.empty()) {
      ad = cuzdanKomutu({"address", std::to_string(yer.hesap)}, "", kod, "", yer);
      if (no != odaNo) return;
      while (!ad.empty() && (ad.back() == '\n' || ad.back() == '\r' || ad.back() == ' ')) ad.pop_back();
      if (kod || !jj1Dogru(ad)) {
        odaDurum(kod ? genis(ad) : std::wstring(D(L"HATA: cüzdan adresi okunamadı. Bu bilgisayarda bir cüzdan olmalı.")));
        return;
      }
    } else {
      ad = isimSade(ad);
      if (!isimMi(ad)) {
        odaDurum(D(L"HATA: İsimde yalnız küçük harf, rakam ve tire olur; en çok 32 karakter."));
        return;
      }
      ad += ".jj";
    }
    std::wstring url = L"http://" + genis(ad) + L".localhost:" + std::to_wstring((agKapi ? agKapi : 7801) + 10) + L"/";
    ShellExecuteW(nullptr, L"open", url.c_str(), nullptr, nullptr, SW_SHOWNORMAL);
    odaDurum(D(L"Tarayıcıda açılıyor: ") + url);
    return;
  }
  if (komut == "#klasor") { // publishes a folder with a finished site (index.html + images, styles, code)
    std::string parola = alanOku(ozParola);
    Silen parolaSil(parola);
    if (parola.empty()) {
      odaDurum(D(L"Önce kasa parolanı yaz, sonra klasörü seç."));
      SetFocus(ozParola);
      return;
    }
    const Iste iste; // before the dialog: a password that is in use is not emptied with the sentence that it has to be typed again (watch.h)
    BROWSEINFOW bi{};
    bi.hwndOwner = ozPencere;
    bi.lpszTitle = D(L"Site klasörünü seç (içinde index.html olmalı)");
    bi.ulFlags = BIF_RETURNONLYFSDIRS | BIF_NEWDIALOGSTYLE;
    wchar_t yol[MAX_PATH] = L"";
#ifdef JJ_DENETIM
    if (denemeKlasor) wcscpy_s(yol, denemeKlasor().c_str());
    else
#endif
    {
      PIDLIST_ABSOLUTE secilen = SHBrowseForFolderW(&bi);
      if (!secilen) return;
      SHGetPathFromIDListW(secilen, yol);
      CoTaskMemFree(secilen);
    }
    if (!yol[0] || no != odaNo) return; // left meanwhile: nothing goes out
    odaDurum(D(L"Site yayınlanıyor…"));
    HCURSOR imlec = SetCursor(LoadCursorW(nullptr, IDC_WAIT));
    std::string c = cuzdanKomutu({"site-publish", dar(yol)}, parola, kod, "", yer);
    SetCursor(imlec);
    if (no == odaNo) SetWindowTextW(ozParola, L"");
    odaBitti(no, "site-publish", c, kod, yer);
    return;
  }
  if (komut == "name-register" && isimSuruyor) { // before anything is typed for it
    odaDurum(isimSuruyorSozu());
    return;
  }
  std::vector<std::string> kalan{komut};
  for (const char* a = o.alanlar[i]; *a; a++) {
    std::string v = alanOku(ozAlan[*a - '0']);
    if (v.empty()) {
      odaDurum(std::wstring(odaAlanEtiketi(*a - '0')) + D(L": boş bırakılamaz."));
      SetFocus(ozAlan[*a - '0']);
      return;
    }
    kalan.push_back(v);
  }
  if ((komut == "msg-send" || komut == "mail-send") && !kimeBagla(kalan[1], yer)) return;
  std::string parola = o.parola[i] ? alanOku(ozParola) : "";
  Silen parolaSil(parola);
  if (o.parola[i] && parola.empty()) {
    odaDurum(D(L"Önce kasa parolanı yaz."));
    SetFocus(ozParola);
    return;
  }
  const Iste iste;
  std::string ek;
  if (paraIsi(komut.c_str())) {
    SetWindowTextW(ozParola, L"");
    std::wstring hata;
    odaDurum(D(L"Şartlar düğümden okunuyor…"));
    if (!onayAl(kalan, ek, hata, ozPencere, ozRenk, yer)) {
      if (hata != D(L"Vazgeçildi. Hiçbir şey gönderilmedi.")) odaBitti(no, komut, dar(hata), 1, yer); // refused after the yes: said like any other result, wherever the user is by now
      else if (no == odaNo) {
        odaSonucYaz(hata); // a name whose purchase ended meanwhile is said above it, and does not take its place
        odaYenile();
      }
      return;
    }
  }
  if (komut ==
      "name-register") { // with the two-step rule for names it waits a few blocks: the work goes on in the background and the window does not freeze (WM_APP + 5 brings the result)
    if (isimSuruyor.exchange(true)) {
      if (no == odaNo) odaDurum(isimSuruyorSozu());
      return;
    }
    {
      std::lock_guard<std::mutex> kl(isimKilit);
      isimAdi = kalan[1];
    }
    if (no == odaNo) odaDurum(D(L"İsim alınıyor. Ağın kuralına göre birkaç saniye ya da birkaç dakika sürer; pencereyi kapatsan da iş arkada tamamlanır."));
    const auto g = std::make_shared<std::string>(cuzdanGirdi(kalan, parola, ek, yer)); // one copy, whoever holds the work
    if (no == odaNo) SetWindowTextW(ozParola, L"");
    const std::string ad = isimSade(kalan[1]);
    isci("isim", [g, biten = OdaYine{ad, isimSatiri(odaIsimListe, ad), false, 6}] /* the first time at once, then with five blocks */ {
      Silen gSil(*g);
      struct Bit {
        ~Bit() { isimSuruyor = false; }
      } bit;
      DWORD k;
      std::string ham = cuzdanUcretli(*g, k, [](const std::wstring&) { return false; }), c = turkceCikti("name-register", ham, k);
      {
        std::lock_guard<std::mutex> kl(isimKilit);
        isimSonuc = c.empty() ? "\n" : c; // it has ended, with a sentence that this program does not know (odaSozu)
        isimKod = k;
        isimBiten = biten;
      }
      kayit("isim alma bitti, kod %lu", k);
      HWND p = ozPencere;
      if (p) PostMessageW(p, WM_APP + 5, 0, 0);
    });
    return;
  }
  if (no == odaNo) odaDurum(D(L"Çalışıyor, birkaç saniye sürer…"));
  HCURSOR imlec = SetCursor(LoadCursorW(nullptr, IDC_WAIT));
  std::string c = komut == "#sayfa" ? sayfaYayinla(kalan[1], kalan[2], parola, kod, yer) : cuzdanKomutu(kalan, parola, kod, ek, yer);
  SetCursor(imlec);
  if (!parola.empty() && no == odaNo) SetWindowTextW(ozParola, L""); // after every piece of work the password is asked again
  if (!kod && (komut == "msg-send" || komut == "mail-send")) {
    c = dar(saatDakika(_time64(nullptr) * 1000)) + "   \u00B7   " + c;
    if (no == odaNo) gidenSil(kalan);
  }
  if (kod && (komut == "msg-send" || komut == "mail-send")) c = gonderiSozu(c);
  if (!kod && komut == "name-transfer") odaYineEkle({isimSade(kalan[1]), "", true, 5});
  odaBitti(no, komut, c, kod, yer);
}
