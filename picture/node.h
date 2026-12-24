// ---------------------------------------------------------------- where the events come from: the running node (with --demo: made up)
// agArz: all JJ made so far · agKazdigi: blocks this node has found since it started · agSoruldu: the node was asked at least once
static std::string agAgi;
static bool agAgiVar = false, agDenemeIsaret = false; // name of the network in the node's rules (agKilit); agAgiVar: read at least once; agDenemeIsaret: the node calls it a test network. Whether it is one: `denemeAgiMi`
static std::atomic<bool> kazmaAcik{false};
static void kazmaOku();
// The real chain has no network name; it is known by the digest of its first block. A chain without a name that does not have this block is somebody's private network: it is not called by the name
// of the real one, and the real wallet is not offered there.
static const char ILK_BLOK[] = "0000e5f1dcb97ce65520e60dadcf0af6a94874b32ee27874eb182f23b73d1780";
static std::atomic<int> agAsil{-1}; // of the node listened to: -1 not known · 0 no name and another first block · 1 the real chain
static void minerSor(); // kazmaAcik: the mining tab is open (written by the UI, read by the network loop)
static std::atomic<int> agCekirdek{0}, agCekirdekVar{0}, agBosta{0}, agBekler{0},
    agHiz{
        0}; // the node's "miner" answer: mining and available threads (0: an old node does not say), only while idle, waiting now, attempts per second
static std::atomic<bool> agVar{false};
static std::atomic<int> agBoy{0}, agBekleyen{0}, agZarf{0}, agKutu{0}, agMail{0}, agSite{0};
static std::atomic<long long> agBakiye{0};
static std::atomic<int> agKilitBoy{0};
static std::atomic<long long> agKesin{-1}, agArz{0};
static std::atomic<int> agKazdigi{0};
static std::atomic<bool> agSoruldu{false};
static std::atomic<int> agUyari{0};
static long long sonBakiye = -1;
static std::atomic<int> agMaden{-1};
// agMaden: does the node mine (-1: an old node does not say)
// agUyari: 1 the clock is far off that of the network, 2 final blocks contradict each other (in both cases the node stops mining; the reason is in agNotlar)
// What the network says (warnings, why it could not start): the short form stands at the bottom of the room, the long one in the window "Ağın durumu". komut: a repair command that can be copied
struct AgNot {
  std::wstring kisa, uzun, komut;
};
static std::vector<AgNot> agNotlar;
static std::string agSurum;
static std::atomic<int> agNesil{0};
static std::atomic<bool> agAciliyor{false},
    agAcilamadi{false}; // agNotlar and agSurum: under agKilit · agNesil: when it changes the room is drawn again
static std::vector<AgNot> notlariOku(const std::string& g, size_t kok);
static bool acilamama(AgNot& n);
static std::wstring genis(const std::string& k, size_t en = 1000);
static std::wstring genisMetin(const std::string& k, size_t en = 40000);
// Text as it came, or the path of a folder that somebody else can have named. It cannot be drawn: there are three ways out, and texts.py knows every place of the third
class Ham {
  std::wstring y;
  friend Ham ham(const std::string& k);
  friend std::wstring genisMetin(const Ham& h, size_t en);           // 1. to the screen: marks that are not seen become boxes, and it has an end
  friend bool aynenGorunur(const std::string& k, size_t en, bool cokSatir); // 2. is it seen exactly as it is
  friend const std::wstring& yolu(const Ham& h);                     // 3. to Windows, as a path or in a request
 public:
  Ham() = default;
  explicit Ham(std::wstring yol) : y(std::move(yol)) {}
  bool empty() const { return y.empty(); }
  void clear() { y.clear(); }
  bool operator==(const Ham& o) const { return !_wcsicmp(y.c_str(), o.y.c_str()); }
};
static Ham ham(const std::string& k);
static const std::wstring& yolu(const Ham& h) { return h.y; }
static std::wstring genis(const Ham& h, size_t en = 1000);
static std::wstring adresKisa(const std::string& a);
static std::mutex agKilit;
static std::string agAd, agOdul, agOdulAdres;
static std::wstring gunlukYolu; // agOdul: the wallet address that receives the JJ this node mines
static bool canli = false;
static int sonBoy = 0, sonBekleyen = 0, sonZarf = 0, sonKutu = 0, sonMail = 0, sonSite = 0;
static void gunluk(const char* bicim, ...) {
  if (gunlukYolu.empty()) return;
  FILE* f = _wfopen(gunlukYolu.c_str(), L"a");
  if (!f) return;
  SYSTEMTIME z;
  GetLocalTime(&z);
  fprintf(f, "%02d:%02d:%02d.%03d ", z.wHour, z.wMinute, z.wSecond, z.wMilliseconds);
  va_list a;
  va_start(a, bicim);
  vfprintf(f, bicim, a);
  va_end(a);
  fputc('\n', f);
  fclose(f);
}
// the user's log ("Günlüğü aç" in the menu): jj-gunluk.txt next to the program, important things only. When it grows it becomes jj-gunluk-eski.txt; two files at most, 1 MB each.
// Never written here: password, 24 words, text of messages or mail, name of a site, recipient and amount. Output of the wallet program goes only through cuzdanKaydi.
static std::mutex kayitDosyaKilit;
static std::wstring kayitYolu(bool eski = false) {
  return (agKlasor.empty() ? programKlasoru() : agKlasor) + (eski ? L"\\jj-gunluk-eski.txt" : L"\\jj-gunluk.txt");
}
static void kayit(const char* bicim, ...) {
  char t[600];
  va_list a;
  va_start(a, bicim);
  vsnprintf(t, sizeof t, D(bicim), a);
  va_end(a);
  for (char* c = t; *c; c++)
    if (*c == '\n' || *c == '\r') *c = ' ';
  gunluk("%s", t);
  if (denetim && agKlasor.empty()) return;
  std::lock_guard<std::mutex> k(kayitDosyaKilit);
  const std::wstring yol = kayitYolu();
  WIN32_FILE_ATTRIBUTE_DATA d;
  if (GetFileAttributesExW(yol.c_str(), GetFileExInfoStandard, &d) && d.nFileSizeLow > 1000000)
    MoveFileExW(yol.c_str(), kayitYolu(true).c_str(), MOVEFILE_REPLACE_EXISTING);
  FILE* f = _wfopen(yol.c_str(), L"a");
  if (!f) return;
  SYSTEMTIME z;
  GetLocalTime(&z);
  fprintf(f, "%04d-%02d-%02d %02d:%02d:%02d %s\n", z.wYear, z.wMonth, z.wDay, z.wHour, z.wMinute, z.wSecond, t);
  fclose(f);
}
static void agNotKoy(std::vector<AgNot>&& y, const std::string& surum, bool aciliyor, bool acilamadi) {
  std::lock_guard<std::mutex> k(agKilit);
  bool ayni = y.size() == agNotlar.size() && surum == agSurum && agAciliyor == aciliyor && agAcilamadi == acilamadi;
  for (size_t i = 0; ayni && i < y.size(); i++) ayni = y[i].kisa == agNotlar[i].kisa && y[i].uzun == agNotlar[i].uzun;
  if (ayni) return;
  agNotlar = std::move(y);
  agSurum = surum;
  agAciliyor = aciliyor;
  agAcilamadi = acilamadi;
  agNesil++;
}
static bool jj1Dogru(const std::string& a);
static std::string kucukYaz(std::string t);
static bool isimMi(const std::string& a);
static std::string isimSade(const std::string& t);
static bool yerelKlasor(const std::wstring& y);
static std::string dugumOzeti(int kapi);
static std::wstring agAyar(const wchar_t* ad);
static void agAyarYaz(const wchar_t* ad, const std::wstring& v);
static void panelGoruntu(HWND p, const std::wstring& png);
static std::atomic<int> agEs{-1};
static std::atomic<long long> agSonBlok{0}, agSaat{0};
static std::atomic<bool> agYetisiyor{
    false}; // agEs: linked computers · agSonBlok: time of the last block · agSaat: clock of the network (ms) · agYetisiyor: old blocks are coming in
static void minerOku(const std::string& c, size_t kok) {
  const std::string m = kok == std::string::npos ? "" : jsonAlan(c, kok, "miner");
  if (m.empty() || m[0] != '{') {
    agCekirdek = agCekirdekVar = agBosta = agBekler = agHiz = 0;
    return;
  }
  agCekirdek = jsonAdet(jsonAlan(m, 0, "threads"));
  agCekirdekVar = jsonAdet(jsonAlan(m, 0, "cores"));
  agBosta = jsonAlan(m, 0, "onlyIdle") == "true";
  agBekler = jsonAlan(m, 0, "waiting") == "true";
  const std::string hz = jsonAlan(m, 0, "speed"); // a measure, with one decimal place
  agHiz = jsonAdet(hz.substr(0, hz.find('.')));
}
// 1 / 0: this chain without a name does or does not begin with the first block of the real one · -1: no answer
static int asilZincirMi(int kapi) {
  for (const wchar_t* yol : {L"/block/", L"/blocks/"}) { // /blocks: an older node gives a list that begins with the block asked for
    std::string b = kapiIstek(kapi, L"GET", yol + std::wstring(ILK_BLOK, ILK_BLOK + sizeof ILK_BLOK - 1), "");
    if (!b.empty() && b[0] == '[') {
      const std::vector<std::string> l = jsonDizi(b);
      b = l.empty() ? "" : l[0];
    }
    if (!b.empty() && b[0] == '{' && jsonCoz(jsonAlan(b, 0, "hash")) == ILK_BLOK && jsonTam(jsonAlan(b, 0, "yukseklik")) == 1) return 1;
  }
  return kapiIstek(kapi, L"GET", L"/rules", "").empty() ? -1 : 0;
}
static std::string izleAdres;
static void izleDongu();
static std::wstring izleOzet();
static void agDongu() {
  std::string asilTepe;
  while (calisiyor) {
    const std::string govde = kapiIstek(agKapi, L"GET", L"/status", "", 4000); // while it works on a block the node can answer late
    std::map<std::string, std::string> d = jsonAlanlar(govde);
    const bool tamam = !d["yukseklik"].empty() && isdigit((unsigned char)d["yukseklik"][0]);
    if (tamam) {
      const std::string odul = jsonCoz(d["odul"]);
      const int y = jsonAdet(d["yukseklik"]);
      agBakiye = odul.empty() || d["bakiye"].empty() ? 0 : jsonTam(jsonAlan(d["bakiye"], 0, odul.c_str()));
      int kilit = jsonAdet(d["kilitYuksekligi"]), uyari = 0;
      const std::string& v2 = d["finalityV2"]; // new finality rule (finalityV2): the final block stands there, kilitYuksekligi no longer advances
      if (!v2.empty() && v2[0] == '{') {
        if (jsonAlan(v2, 0, "active") == "true") kilit = std::max(kilit, jsonAdet(jsonAlan(v2, 0, "kilit")));
        const std::string dur = jsonAlan(v2, 0, "halted");
        if (dur.size() > 2 && dur[0] == '"') uyari = 2;
      }
      if (!uyari && !d["clockWarning"].empty()) uyari = 1;
      agKilitBoy = kilit;
      agUyari = uyari;
      agNotKoy(notlariOku(govde, 0), jsonCoz(d["version"]), false, false);
      const std::string kesin = d["kesinOdul"];
      agKesin = !kesin.empty() && isdigit((unsigned char)kesin[0]) ? jsonTam(kesin) : -1;
      agArz = std::max(0LL, jsonTam(d["arz"]));
      agKazdigi = jsonAdet(d["kazdigi"]);
      if (kazmaAcik) {
        minerSor();
        kazmaOku();
      }
      const std::string& kr = d["kural"];
      const std::string ag = !kr.empty() && kr[0] == '{' ? jsonCoz(jsonAlan(kr, 0, "network")) : "";
      const bool kuralVar = !kr.empty() && kr[0] == '{';
      if (!kuralVar || !ag.empty()) agAsil = -1;
      else if (agAsil != 1 || d["tepe"] != asilTepe) agAsil = asilZincirMi(agKapi); // asked again at every new last block: another chain, or another node, may answer now
      asilTepe = d["tepe"];
      {
        std::lock_guard<std::mutex> k(agKilit);
        agAd = jsonCoz(d["ad"]);
        agOdul = odul;
        agOdulAdres = jsonCoz(d["odulAdres"]);
        agAgi = ag;
        agDenemeIsaret = !d["testNetwork"].empty();
        agAgiVar = kuralVar; // a node that does not say its rules: which network it is is not known
      }
      agMaden = d["mining"] == "true" ? 1 : d["mining"] == "false" ? 0 : -1;
      {
        static int once = -1;
        static long long artti = 0;
        const long long son = jsonTam(d["sonZaman"]), saat = jsonTam(d["agSaati"]);
        if (once >= 0 && y > once) artti = saat;
        once = y;
        agEs = d["esSayisi"].empty() ? -1 : jsonAdet(d["esSayisi"]);
        agSonBlok = son;
        agSaat = saat;
        agYetisiyor = saat - son > 1800000 && artti && saat - artti < 60000;
      }
      agBoy = y;
      agBekleyen = jsonAdet(d["bekleyen"]);
      agZarf = jsonAdet(d["zarf"]);
      agKutu = jsonAdet(d["adresKutu"]);
      agMail = jsonAdet(d["mailSayisi"]);
      agSite = jsonAdet(d["siteIstek"]);
    } else {
      agAsil = -1;
      { // the name of the network goes with the node: another one can answer next, and until it has said which it is no wallet is open
        std::lock_guard<std::mutex> k(agKilit);
        agAgi.clear();
        agAgiVar = agDenemeIsaret = false;
      }
      const bool aciliyor = jsonCoz(d["hata"]) == "opening";
      AgNot n;
      std::vector<AgNot> l;
      if (!aciliyor && acilamama(n)) l.push_back(n);
      const bool var = !l.empty();
      agNotKoy(std::move(l), "", aciliyor, var);
    } // no node: is it starting, or could it not start (the reason stands in its own log)
    agSoruldu = true;
    if (agVar.exchange(tamam) != tamam) kayit(tamam ? D("ag: baglandi, kapi %d") : D("ag: baglanti yok, kapi %d"), agKapi);
    Sleep(1000);
  }
}
// health of the network from what the node says (/status): a short sentence and its explanation. iyi: nothing to do
static bool saglik(std::wstring& kisa, std::wstring& uzun) {
  const long long dk = std::max(0LL, agSaat - agSonBlok) / 60000;
  const int es = agEs;
  const std::wstring ne = dk < 1      ? D(L"az önce")
                          : dk < 120  ? std::to_wstring(dk) + D(L" dakika önce")
                          : dk < 2880 ? std::to_wstring(dk / 60) + D(L" saat önce")
                                      : std::to_wstring(dk / 1440) + D(L" gün önce");
  if (es < 0 || !agSonBlok) {
    kisa = D(L"Ağ çalışıyor");
    uzun.clear();
    return true;
  }
  if (agYetisiyor) {
    kisa = D(L"Ağa yetişiyor");
    uzun = D(L"Eksik bloklar indiriliyor. Bitene kadar bakiyen eski görünebilir.");
    return true;
  }
  if (es == 0) {
    kisa = D(L"Tek başına");
    uzun = D(L"Şu an bağlı başka bilgisayar yok. İnternetini kontrol et; bağlanınca eksik bloklar kendiliğinden gelir. Son blok ") + ne + L".";
    return false;
  }
  if (dk >= 30) {
    kisa = D(L"Yeni blok gelmiyor");
    uzun = D(L"Son blok ") + ne + D(L" geldi, ") + std::to_wstring(es) +
           D(L" bilgisayara bağlı. Ağda şu an kimse kazmıyor olabilir; bekleyen işlemler ilk blokta işlenir.");
    return false;
  }
  kisa = D(L"Ağ çalışıyor");
  uzun = D(L"Son blok ") + ne + D(L" geldi, ") + std::to_wstring(es) + D(L" bilgisayara bağlı.");
  return true;
}
static void olaylar(float dt) {
  {
    std::vector<KayitOlay> gelen;
    {
      std::lock_guard<std::mutex> kl(kayitKilit);
      gelen.swap(kayitOlaylar);
    } // a real transaction: from the sender's tip along the branch into the JJ (it enters the chain), from the JJ out to the tip it arrives at
    if (gelen.size() > 200) gelen.resize(200); // more cannot be seen, and drawing must not wait for a node that sends many
    std::map<int, int> once;                   // how many before this one left the same tip
    for (const KayitOlay& e : gelen) {
      if (e.a < 0 || e.a >= (int)uclar.size()) continue;
      islemSayisi++;
      Parca p{};
      p.tur = GIRIS;
      p.uc = e.a;
      p.cikis = (e.b >= 0 && e.b < (int)uclar.size() && e.b != e.a) ? e.b : -1;
      p.renk[0] = 255;
      p.renk[1] = 236;
      p.renk[2] = 200;
      p.t = 1 + 0.14f * once[e.a]++;
      p.hiz = 0.40f;
      p.boyut = 5;
      parcalar.push_back(p); // transactions leaving the same tip at the same moment follow one another (so that they are not seen as one)
      if (p.cikis >= 0) gunluk("agdan islem: uc %d -> JJ -> uc %d", e.a, p.cikis);
      else gunluk("agdan islem: uc %d -> JJ", e.a);
    }
  }
  if (agKapi && agVar) { // live: only events that come from the network
    int y = agBoy, b = agBekleyen, zf = agZarf, kt = agKutu, ml = agMail, st = agSite;
    if (!canli) {
      canli = true;
      sonBoy = y;
      sonBekleyen = b;
      sonZarf = zf;
      sonKutu = kt;
      sonMail = ml;
      sonSite = st;
      islemSayisi = mesajSayisi = mailSayisi = siteSayisi = 0;
      gunluk("ag: dinleniyor, boy %d", y);
    } // the numbers show only what comes from the network
    if (y < sonBoy || y - sonBoy > 6) sonBoy = y - (y > sonBoy ? 1 : 0);
    for (; sonBoy < y; sonBoy++) {
      blokCikti();
      gunluk("agdan blok %d", sonBoy + 1);
    }
    for (int i = sonZarf; i < zf && i < sonZarf + 6; i++) {
      mesajGitti();
      gunluk("agdan mesaj");
    }
    for (int i = sonKutu; i < kt && i < sonKutu + 6; i++) {
      siteIstendi();
      gunluk("agdan isim kutusu");
    }
    for (int i = sonMail; i < ml && i < sonMail + 6; i++) {
      mailGitti();
      gunluk("agdan mail");
    }
    for (int i = sonSite; i < st && i < sonSite + 6; i++) {
      siteIstendi();
      gunluk("agdan sayfa acilisi");
    }
    sonBekleyen = b;
    sonZarf = zf;
    sonKutu = kt;
    sonMail = ml;
    sonSite = st;
    blok = y;
    basilan = (int)(agArz / 100000000);
    long long bk = agBakiye;
    if (bk != sonBakiye) {
      sonBakiye = bk;
      std::string a;
      {
        std::lock_guard<std::mutex> k(agKilit);
        a = agOdulAdres;
      }
      gunluk("kazma cuzdani %s bakiyesi %.2f JJ", jj1Dogru(a) ? a.c_str() : "?", bk / 1e8);
    }
  } else if (!demo) return;                   // the node does not answer: the picture stands still, no event is invented
  else {                                      // made up: only with --demo
    if (olay.sayi() < dt / 8.0) blokCikti();  // a block every 8 seconds on average
    if (olay.sayi() < dt / 3.0) islemGecti(); // a transaction every 3 seconds on average
    if (olay.sayi() < dt * 2.0) mesajGitti();
    if (olay.sayi() < dt * 0.5) mailGitti();
    if (olay.sayi() < dt * 0.35) siteIstendi();
  }
  if ((!canli || agMaden == 1 || (agMaden < 0 && agKazdigi > 0)) && olay.sayi() < dt * 0.8)
    kivilcim(0); // amber spark: mining. With a node, only if this node mines (has found a block); single attempts cannot be seen
}
