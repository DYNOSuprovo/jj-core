// ---------------------------------------------------------------- wallet gateway: what sites ask of the wallet
// A JJ site leaves its request at the node. Here it is read from the node, the user is asked IN THIS WINDOW, the password is typed here,
// the wallet program does the work (jjnet gateway-job) and the result is left at the node. Neither the site nor the node sees key or password.
// The node's side: src/node.rs "WALLET GATEWAY" (/wallet-requests, /wallet-result; the key file kapi-anahtari.txt is in the node's data folder)
// A request is held only in the fields below, all of them shown in the window. The job for the wallet program is written anew from them (kapiIsi); the text that came from the node goes no further.
struct KapiIstek {
  std::string no, site, tur, kime, konu, metin, miktar;
  std::string adres; // of a mail: the full address of the recipient, found by the wallet program
  int kapi = 0;      // the node the request came from; the answer goes to that one only
  KasaYeri yer;      // the wallet that answers it, read when the request is taken up: shown in the window, and used for the job. If another one is chosen by then, nothing is done
  std::string hesapAdresi;
};
static std::mutex kapiKilit;
static KapiIstek kapiSiradaki, kapiAcik;
static std::atomic<bool> kapiBekliyor{false};
static std::wstring kapiAnahtarYolu;
static HWND kapiPencere = nullptr, kapiParola = nullptr, kapiDurumYazi = nullptr, kapiIzin = nullptr;
static std::wstring kapiPngTur;
enum { KP_PAROLA = 301, KP_IZIN, KP_RED };
// ---- the node's warnings (/status) and why it could not start (its own log), as short notes in Turkish. The important ones first.
// The sentences come in English (src/node.rs, votelog.rs, peers.rs, rules.rs, node/resync_run.rs); an unknown one is not shown raw but goes to the log.
static std::wstring esAdi(const std::string& url) { return genis(url.rfind("http://", 0) == 0 ? url.substr(7) : url, 260); }
static void notTaninmadi(const std::string& t) {
  static std::mutex k;
  static std::map<std::string, bool> g;
  std::string a;
  for (char c : t)
    if (!isdigit((unsigned char)c)) a += c;
  std::lock_guard<std::mutex> l(k);
  if (g.size() < 200 && !g[a]) {
    g[a] = true;
    kayit("ag: taninmayan uyari: %d karakter, isaret %s", (int)t.size(), kutuOzet(a).substr(0, 8).c_str()); // not its words: they are the node's
  }
} // the same sentence is written once (even if its numbers change)
static std::vector<AgNot> notlariOku(const std::string& g, size_t kok) {
  std::vector<AgNot> l;
  std::vector<std::string> y;
  auto koy = [&](const std::wstring& kisa, const std::wstring& uzun) {
    if (l.size() >= 40) return; // each new one is compared with all of them
    for (const AgNot& n : l)
      if (n.kisa == kisa) return;
    l.push_back({kisa, uzun, L""});
  };
  auto tut = [&](const std::string& t, const char* kalip) {
    y.clear();
    return kalipTut(t.c_str(), kalip, y);
  };
  auto Y = [&](size_t i) { return genis(y[i], 260); }; // sentences of the node: foreign text
  auto ilk = [](std::vector<std::string> v) { // a node has a few warnings, not thousands
    if (v.size() > 200) v.resize(200);
    return v;
  };
  const std::string v2 = jsonAlan(g, kok, "finalityV2");
  const bool v2Var = !v2.empty() && v2[0] == '{';
  auto V = [&](const char* a) { return v2Var ? jsonAlan(v2, 0, a) : std::string(); };
  const std::string durdu = jsonCoz(V("halted"));
  if (!durdu.empty())
    koy(D(L"Kazma durdu: ağda birbiriyle çelişen kesinleşmiş bloklar var."),
        D(L"Düğüm kazmayı ve oy vermeyi bıraktı; kayıtları sunmaya devam ediyor. Hangi zincirin izleneceğine karar verilene kadar böyle kalır."));
  if (!jsonAlan(g, kok, "clockWarning").empty())
    koy(D(L"Kazma durdu: bilgisayarının saati ağdan çok farklı."),
        D(L"Windows saatini düzelt. Düğüm saati kendisi yeniden ölçer ve kazmaya devam eder."));
  {
    std::wstring d;
    bool bekleyen = false,
         eksik = false; // blocks wait in memory and are written when there is space (src/appends.rs): first make space, then close the node
    for (const std::string& h : ilk(jsonDizi(jsonAlan(g, kok, "diskWarnings")))) {
      std::string t = jsonCoz(h);
      if (tut(t, "cannot read back * blocks from * (the first: *)")) {
        koy(D(L"Diskteki zincir dosyasında okunamayan bloklar var."),
            Y(0) + D(L" blok ") + Y(1) +
                D(L" dosyasından geri okunamıyor. Disk bozuluyor olabilir: diski denetle, sonra ağı yeniden başlat. Eksik bloklar öteki düğümlerden yeniden alınır."));
        continue;
      }
      if (!d.empty()) d += L", ";
      if (tut(t, "cannot write *: *; * blocks wait in memory")) {
        d += Y(0) + L" (" + genis(y.back(), 260) + D(L" blok bekliyor)");
        bekleyen = true;
      } else if (tut(t, "cannot write *: *; * lines not stored")) {
        d += Y(0) + L" (" + genis(y.back(), 260) + D(L" satır)");
        eksik = true;
      } else if (tut(t, "cannot write *: *")) d += Y(0);
      else {
        notTaninmadi(t);
        d += D(L"bir dosya");
      }
    }
    if (!d.empty())
      koy(D(L"Diske yazılamıyor. Düğümü kapatmadan önce yer aç."),
          D(L"Yazılamayan: ") + d + L"." +
              (bekleyen
                   ? D(L" Bloklar bellekte bekliyor; diskte yer açılınca kendiliğinden yazılır. Yer açmadan kapatırsan bekleyen bloklar kaybolur ve yalnız öteki düğümlerden geri alınabilir.")
                   : D(L" Diskte yer açılınca düğüm yazmaya kendiliğinden devam eder.")) +
              (eksik ? D(L" Yazılamayan satırlar yeniden açılışta yalnız öteki düğümlerden alınabilir.") : L""));
  }
  {
    const std::string e = jsonAlan(g, kok, "entryCheckpoint"),
                      a = !e.empty() && e[0] == '{' ? jsonAlan(e, 0, "left") : std::string(); // entry point (join.json), PROTOCOL.md
    if (!a.empty() && a[0] == '{')
      koy(D(L"Düğüm yanlış bir daldaydı, doğru zincire geçti."),
          yerlestir(
              D(L"{1}. bloktan sonraki {2} blok bırakıldı. Yalnız o dalda olan ödemeler ve isimler geçerli değil; beklediğin bir ödeme varsa şimdi zincirde mi diye bak. Bırakılan bloklar silinmedi: {3}."),
              {genis(jsonAlan(a, 0, "after")), genis(jsonAlan(a, 0, "blocks")), genis(jsonCoz(jsonAlan(a, 0, "file")), 260)}));
    else if (!e.empty() && e[0] == '{' && jsonAlan(e, 0, "reached") == "false")
      koy(D(L"Zincir indiriliyor."), D(L"Düğüm ") + genis(jsonAlan(e, 0, "height")) + D(L". bloktaki giriş noktasına ulaşınca kazmaya başlar."));
  }
  for (const std::string& h : ilk(jsonDizi(jsonAlan(g, kok, "peerWarnings")))) {
    const std::string t = jsonCoz(h);
    if (tut(t, "no new block for * s")) {
      const int sn = jsonAdet(y[0]);
      koy(sn < 7200 ? std::to_wstring(std::max(1, sn / 60)) + D(L" dakikadır yeni blok gelmiyor.")
                    : std::to_wstring(sn / 3600) + D(L" saattir yeni blok gelmiyor."),
          D(L"Ağda şu an kimse kazmıyor ya da düğümün öteki düğümlerle bağlantısı kopmuş. İnternet bağlantına bak."));
    } else if (tut(t, "all * outgoing peers are in one network group (*)"))
      koy(D(L"Bağlı olduğun düğümlerin hepsi aynı ağda."),
          Y(0) + D(L" düğümün hepsi aynı ağ grubunda (") + Y(1) +
              D(L"). Başka yerlerdeki düğümlere de bağlanırsan, tek bir kişinin sana yanlış zincir göstermesi zorlaşır."));
    else if (tut(t, "*: peer announces rules from height * that this node does not have"))
      koy(D(L"Ağda ") + Y(1) + D(L". bloktan sonrası için yeni kurallar duyuruluyor."),
          D(L"Bu düğümde o kurallar yok. Duyuran: ") + esAdi(y[0]) +
              D(L". Duyuru doğruysa o bloktan önce programı ve kural dosyasını güncelle; yoksa düğümün ağdan ayrı düşer."));
    else if (tut(t, "*: this node has rules from height * that the peer does not announce"))
      koy(D(L"Bir düğüm ") + Y(1) + D(L". bloktan sonraki kurallara geçmemiş."),
          D(L"Geçmeyen: ") + esAdi(y[0]) + D(L". O bloğa kadar güncellenmezse bu düğümle bağlantısı kesilir."));
    else if (t.find(" claims final block ") != std::string::npos) {
    } // below, in unverifiedFinals
    else {
      notTaninmadi(t);
      koy(D(L"Düğüm, bağlantılarıyla ilgili bir uyarı veriyor."), D(L"Ayrıntısı düğümün kendi kaydında yazıyor."));
    }
  }
  for (const std::string& h : ilk(jsonDizi(V("unverifiedFinals")))) {
    if (h.empty() || h[0] != '{') continue;
    const std::wstring es = esAdi(jsonCoz(jsonAlan(h, 0, "peer"))), boy = genis(jsonAlan(h, 0, "height"));
    if (jsonCoz(jsonAlan(h, 0, "kind")) == "conflicting")
      koy(D(L"Bir düğüm, buradaki kayıtla çelişen bir kesinleşmiş blok bildiriyor."),
          yerlestir(
              D(L"{1} düğümü {2}. blok için başka bir kayıt gösteriyor. Bu düğüm onu doğrulayamadı ve hiçbir şeyi durdurmadı. Uyarı sürerse hangisinin doğru olduğuna bakılmalı."),
              {es, boy}));
    else
      koy(D(L"Bir düğüm daha ileride bir kesinleşmiş blok bildiriyor."),
          yerlestir(
              D(L"{1} düğümü {2}. bloğu kesinleşmiş gösteriyor. Bu düğüm onu henüz doğrulayamadı. Geriden geliyorsa eksiğini kendisi tamamlar."),
              {es, boy}));
  }
  {
    std::vector<std::string> d = jsonDizi(V("ignoredBranches"));
    if (!d.empty() && d.back()[0] == '{')
      koy(d.size() == 1 ? D(L"Ağdaki ayrı bir dal yok sayıldı.") : D(L"Ağdaki ") + std::to_wstring(d.size()) + D(L" ayrı dal yok sayıldı."),
          D(L"Dal ") + genis(jsonAlan(d.back(), 0, "fork")) +
              D(L". bloktan sonra ayrılıyor ve buradaki kesinleşmiş bloklarla çelişiyor. Düğüm kendi zincirinde çalışmayı sürdürüyor."));
  }
  {
    const std::string r = V("resync");
    FILETIME f;
    GetSystemTimeAsFileTime(&f);
    const long long simdi = (((long long)f.dwHighDateTime << 32 | f.dwLowDateTime) - 116444736000000000LL) / 10000;
    if (!r.empty() && r[0] == '{' && simdi - jsonTam(jsonAlan(r, 0, "time")) < 86400000LL) {
      const std::string t = jsonCoz(jsonAlan(r, 0, "text")); // within the last day
      if (tut(t, "started from *"))
        koy(D(L"Düğüm zincirin uzun bir bölümünü yeniden alıyor."),
            D(L"Başka bir düğümün zinciri blok blok denetleniyor. Bitene kadar eldeki zincir geçerli."));
      else if (tut(t, "* blocks above height * taken from *; the tip is now *"))
        koy(D(L"Zincirin son ") + Y(0) + D(L" bloğu değişti."),
            yerlestir(D(L"{1}. bloktan sonrası {2} düğümünden alındı ve doğrulandı. O bloktan sonraki işlemlerin değişmiş olabilir; bakiyene bak."),
                      {Y(1), esAdi(y[2])}));
      else if (tut(t, "refused, the chain of * is not followed: *"))
        koy(D(L"Ağda izlenmeyen başka bir zincir var."),
            esAdi(y[0]) +
                D(L" düğümünün zinciri çok eski bir bloktan ayrılıyor. Düğüm kendiliğinden ona geçmez. Doğru zincir oysa karar vermen gerekir."));
      else koy(D(L"Zincirin yeniden alınması sonuç vermedi."), D(L"Düğüm kendi zinciriyle çalışmayı sürdürüyor."));
    }
  }
  const std::string bas = jsonCoz(V("startWarning")), son = V("final");
  const bool kesinVar = !son.empty() && son[0] == '{' && jsonAdet(jsonAlan(son, 0, "height")) > 0;
  if (tut(bas, "the finality start block * has * members, fewer than finalityMinMembers *: *"))
    koy(D(L"Kesinleşme için yeterli üye yok."),
        D(L"Başlangıç bloğunda ") + Y(1) + D(L" üye var, en az ") + Y(2) + D(L" gerekiyor. Üye sayısı yetene kadar hiçbir ödeme kesinleşmez."));
  else if (tut(bas, "finalityV2Height is 1: *(around block *)*") && !kesinVar)
    koy(D(L"İlk kesinleşen blok yaklaşık ") + Y(1) + D(L". blokta gelecek."), D(L"Ağ yeni. O zamana kadar hiçbir ödeme kesinleşmiş sayılmaz."));
  else {
    if (!bas.empty() && bas.rfind("finalityV2Height is 1", 0) != 0) {
      notTaninmadi(bas);
      koy(D(L"Kesinleşme kuralı için bir uyarı var."), D(L"Ayrıntısı düğümün kendi kaydında yazıyor."));
    }
    if (V("warning") == "true")
      koy(genis(V("noFinalityBlocks")) + D(L" bloktur yeni kesinleşen blok yok."),
          D(L"Bir bloğun kesinleşmesi için üyelerin üçte ikisinden fazlasının oyu gerekir. Büyük ödemelerde kesinleşmeyi bekle."));
  }
  if (durdu.empty()) {
    const std::string kr = V("voteQuarantine"), w = jsonCoz(V("voteWarning"));
    if (!kr.empty() && kr[0] == '{') {
      const std::string b = jsonAlan(kr, 0, "waitsForJustified");
      std::wstring u = D(L"Oy kaydı eksik ya da yedekten gelmiş olabilir. Düğüm aynı konuda iki farklı oy vermemek için bekliyor. ");
      if (!b.empty() && isdigit((unsigned char)b[0]))
        u += yerlestir(D(L"{1}. bloğun üstünde bir blok onaylanınca oylar kendiliğinden başlar."), {genis(b)});
      else if (w.rfind("no peer has answered", 0) == 0) u += D(L"Henüz hiçbir düğüm cevap vermedi.");
      else if (w.rfind("only one peer has answered", 0) == 0) u += D(L"Yalnız bir düğüm cevap verdi; ikincisi en çok 10 dakika beklenir.");
      else u += D(L"Önce öteki düğümlerle eşleşmesi gerekiyor.");
      koy(D(L"Bu düğüm şimdilik oy vermiyor."), u);
    } else if (!w.empty()) {
      if (w.find("--finality 0") != std::string::npos)
        koy(D(L"Bu düğümde oy verme kapalı."), D(L"Düğüm oy vermeyecek biçimde başlatılmış. Kazmaya ve bakiyene etkisi yok."));
      else if (tut(w, "finality v2 starts at height *"))
        koy(D(L"Yeni kesinleşme kuralı ") + Y(0) + D(L". blokta başlıyor."), D(L"O bloğa kadar eski kural geçerli. Senin bir şey yapman gerekmez."));
      else if (w.rfind("no finality votes until the chain", 0) == 0)
        koy(D(L"Zincir güncellenene kadar oy verilmiyor."), D(L"Düğüm eksik blokları alıyor; son bloğa yetişince oy vermeye başlar."));
      else if (tut(w, "finality cannot advance: the epoch set has * members, finalityMinMembers is *;*"))
        koy(D(L"Kesinleşme ilerlemiyor: yeterli üye yok."),
            D(L"Bu dönemde ") + Y(0) + D(L" üye var, en az ") + Y(1) + D(L" gerekiyor. Üyeler her dönemin başında yeniden belirlenir."));
      else if (w.rfind("this node is a candidate", 0) == 0)
        koy(D(L"Bu düğüm üyeliğe aday; oyları henüz sayılmıyor."),
            D(L"Üyeler her dönemin başında yeniden belirlenir. Düğümünü açık tutman yeterli."));
      else if (
          w.find("neither in the epoch set nor a candidate") !=
          std::string::
              npos) { // not written at an ordinary node that is no member; only at one that has voted before (as member or candidate) or has a bond
        const std::string bg = V("bonds"), kendi = !bg.empty() && bg[0] == '{' ? jsonAlan(bg, 0, "own") : "";
        if (jsonAdet(V("votes")) > 0 || V("candidate") == "true" || (!kendi.empty() && kendi[0] == '{'))
          koy(D(L"Bu düğüm üye değil, oy vermiyor."),
              D(L"Üye olmak için düğümün düzenli çalışıp yeterli puan toplaması gerekir. Kazmaya ve bakiyene etkisi yok."));
      } else if (w.find("vote log") != std::string::npos) {
        const bool satir = tut(w, "*damaged at line *, offset *");
        koy(D(L"Oy kaydı okunamıyor; bu düğüm oy vermiyor."),
            satir ? D(L"oy-kaydi.jsonl dosyasının ") + Y(1) +
                        D(L". satırı bozuk. O satırı sağlam bir kopyadan düzeltmek gerekiyor; dosyayı silme. Kazmaya etkisi yok.")
                  : D(L"oy-kaydi.jsonl dosyasına bakmak gerekiyor; dosyayı silme. Kazmaya etkisi yok."));
      } else {
        notTaninmadi(w);
        koy(D(L"Bu düğüm şu an oy vermiyor."), D(L"Ayrıntısı düğümün kendi kaydında yazıyor."));
      }
    }
  }
  return l;
}
// the node's log: output of the node the supervisor started, %USERPROFILE%/JJ/kazici.txt. In the check build only the file given with --dugum-kaydi is read.
static std::wstring dugumKaydi;
static std::wstring dugumKaydiYolu() {
  if (!dugumKaydi.empty() || !ana || denetim) return dugumKaydi;
  std::wstring k = kasaDosyasi();
  if (k.empty()) return L"";
  k = k.substr(0, k.find_last_of(L'\\') + 1);
  std::string ad = "kazici.txt";
  const std::string b = jsonDosya(k + L"bekci.json");
  if (!b.empty() && b[0] == '{')
    for (const std::string& is : jsonDizi(jsonAlan(b, 0, "isler"))) {
      if (is[0] != '{') continue;
      std::vector<std::string> a = jsonDizi(jsonAlan(is, 0, "arg"));
      if (a.empty()) continue;
      const std::string i0 = jsonCoz(a[0]);
      if (i0 != "mine" && i0 != "node") continue;
      std::string ky = jsonCoz(jsonAlan(is, 0, "kayit"));
      ad = ky.empty() ? jsonCoz(jsonAlan(is, 0, "ad")) + ".txt" : ky;
      break;
    }
  for (char h : ad) // the name of a file beside it, not a way to somewhere else
    if (!isalnum((unsigned char)h) && !strchr("._-", h)) return L"";
  return k + yolu(ham(ad));
}
// Why the node could not start in its last attempt. Only the last attempt in the log counts: if "ready" came after it the node did start and was closed later.
static bool acilamama(AgNot& n) {
  const std::wstring yol = dugumKaydiYolu();
  if (yol.empty()) return false;
  FILE* f = _wfopen(yol.c_str(), L"rb");
  if (!f) return false;
  std::string t;
  {
    _fseeki64(f, 0, SEEK_END);
    long long b = _ftelli64(f);
    _fseeki64(f, std::max(0LL, b - 65536), SEEK_SET);
    char p[8192];
    size_t k;
    while ((k = fread(p, 1, sizeof p, f)) > 0) t.append(p, k);
    fclose(f);
  }
  std::string s;
  size_t i = 0;
  while (i < t.size()) {
    size_t j = t.find('\n', i);
    if (j == std::string::npos) j = t.size();
    std::string l = t.substr(i, j - i);
    i = j + 1;
    while (!l.empty() && l.back() == '\r') l.pop_back();
    if (l.find(" ready http") != std::string::npos) s.clear();
    else if (l.find("node not starting)") != std::string::npos || l.find(" RULES INVALID: ") != std::string::npos ||
             l.find(" INVALID NETWORK NAME: ") != std::string::npos || l.find("cannot open port") != std::string::npos ||
             l.find("cannot read node identity") != std::string::npos)
      s = l;
  }
  if (s.empty()) return false;
  auto var = [&](const char* k) { return s.find(k) != std::string::npos; };
  std::vector<std::string> y;
  size_t a;
  n = AgNot{};
  if ((a = s.find("CHAIN FILE DAMAGED: ")) != std::string::npos) {
    const std::string d = s.substr(a);
    std::string klasor;
    {
      size_t k = d.find("jjnet repair-chain --data \"");
      if (k != std::string::npos) {
        k += 27;
        klasor = d.substr(k, d.find('"', k) - k);
      }
    }
    const bool satir = kalipTut(d.c_str(), "CHAIN FILE DAMAGED: * at byte * (line *): *", y) && y[2] != "0";
    if (!satir) {
      n.kisa = D(L"Düğüm açılamadı: zincir dosyası okunamıyor.");
      n.uzun = D(L"zincir.jsonl dosyasını başka bir program tutuyor ya da diskte bir sorun var. Bilgisayarı yeniden başlatıp bir daha dene.");
      return true;
    }
    n.kisa = D(L"Düğüm açılamadı: zincir dosyası zarar görmüş.");
    n.uzun =
        D(L"Dosyanın ") + genis(y[2]) +
        D(L". satırı bozuk; ondan önceki bloklar sağlam. Onarmak için düğümü durdur, aşağıdaki komutu Komut İstemi’nde çalıştır, sonra düğümü yeniden aç. Bozuk dosya silinmez, başka adla saklanır. Eksik bloklar öteki düğümlerden gelir.");
    if (yerelKlasor(yolu(ham(klasor))) && aynenGorunur(klasor, 260, false)) n.komut = Komut({jjnetYolu(), L"repair-chain", L"--data", genis(klasor)}).satir();
  } else if (var("RULES MISSING: the data directory has a chain")) {
    n.kisa = D(L"Düğüm açılamadı: ağın kural dosyası yok.");
    n.uzun = D(
        L"Zincir yerinde duruyor, ama yanındaki rules.json dosyası eksik. Dosyayı son yedekten zincir klasörüne geri koy ve ağı yeniden başlat. Zincir kuralsız okunamaz.");
  } else if (var("RULES MISSING: ") || var("RULES NOT FOUND: ")) {
    n.kisa = D(L"Düğüm açılamadı: ağın kuralları alınamadı.");
    n.uzun = D(
        L"Bu klasörde kural dosyası (rules.json) yok. Ağdaki başka bir düğümün kural dosyasını zincir klasörüne koy ya da düğümü kural özetiyle başlat.");
  } else if (var("RULES FILE BROKEN: ") || var("RULES INVALID: ")) {
    n.kisa = D(L"Düğüm açılamadı: ağın kural dosyası bozuk.");
    n.uzun = D(L"rules.json okunamıyor ya da içindeki kurallar geçersiz. Dosyayı son yedekten zincir klasörüne geri koy ve ağı yeniden başlat.");
  } else if (var("RULES HASH ")) {
    n.kisa = D(L"Düğüm açılamadı: kural özeti tutmuyor.");
    n.uzun = D(L"Düğümün başlatma ayarında yazan kural özeti, kural dosyasınınkinden farklı. Hangisinin doğru olduğunu ağı kuran kişiye sor.");
  } else if (var("NETWORK MISMATCH: ") || var("INVALID NETWORK NAME: ")) {
    n.kisa = D(L"Düğüm açılamadı: ağın adı tutmuyor.");
    n.uzun = D(L"Başlatma ayarında yazan ağ adı, bu klasördeki zincirin ağı değil. Veri klasörü yanlış seçilmiş olabilir.");
  } else if (var("cannot write rules.json")) {
    n.kisa = D(L"Düğüm açılamadı: zincir klasörüne yazılamıyor.");
    n.uzun = D(L"Disk dolu olabilir. Diskte yer aç ve ağı yeniden başlat.");
  } else if (var("cannot open port") && var("Windows does not allow it")) {
    n.kisa = D(L"Düğüm açılamadı: Windows bu kapıyı kendine ayırmış.");
    n.uzun = D(
        L"Başka bir program kapıyı tutmuyor. Bilgisayarı yeniden başlat; Windows açılışta çoğu zaman başka kapılar ayırır. Yine olmazsa kapının bir kez yönetici olarak ayrılması gerekir.");
  } else if (var("cannot open port")) {
    n.kisa = D(L"Düğüm açılamadı: kapısını başka bir program kullanıyor.");
    n.uzun = D(L"Aynı anda iki düğüm açılmış olabilir. Bilgisayarı yeniden başlatıp bir daha dene.");
  } else if (var("cannot read node identity") || var("NOISE KEY: ")) {
    n.kisa = D(L"Düğüm açılamadı: kimlik dosyası okunamıyor.");
    n.uzun = D(L"Zincir klasöründeki kimlik.json ya da noise-key.json bozuk. Dosyayı son yedekten geri koy.");
  } else {
    n.kisa = D(L"Düğüm açılamadı.");
    n.uzun = D(L"Nedeni düğümün kaydında yazıyor: ") + yol;
    notTaninmadi(s);
  }
  return true;
}
// key of the gateway: the node makes a new one at every start and writes it into its data folder; sites cannot read that file
// Only the folder that belongs to the node on this port gives a key (agListeBak pairs them, by the digest of the rules). If there is none the answer is empty and nothing is sent: the key of one node never goes to another
static std::string kapiAnahtari(int kapi) { // (the mining tab uses it too)
  std::wstring yol = kapiAnahtarYolu;
  if (yol.empty()) {
    std::string ozet;
    {
      std::lock_guard<std::mutex> l(agListeKilit);
      for (const AgSecenek& a : agListe)
        if (a.kapi == kapi && a.acik && !a.klasor.empty()) yol = yolu(a.klasor) + L"\\kapi-anahtari.txt", ozet = a.ozet;
    }
    if (yol.empty() || ozet.empty() || dugumOzeti(kapi) != ozet) return ""; // the list can be 12 seconds old: does a node with the rules of this folder still answer here
  }
  std::string a = yol.empty() ? "" : dosyaOku(yol);
  while (!a.empty() && isspace((unsigned char)a.back())) a.pop_back();
  for (char c : a)
    if (!isalnum((unsigned char)c)) return "";
  return a.size() > 128 ? "" : a;
}
static std::string kapiListe(int kapi) { // the requests that wait at this node, raw
  const std::string a = kapiAnahtari(kapi);
  if (a.empty()) return "";
  const std::string l = kapiIstek(kapi, L"POST", L"/wallet-requests", "{\"anahtar\":" + jsonMetin(a) + "}");
  static std::atomic<int> once{-1};
  const int simdi = !l.empty() && l[0] == '[';
  if (!l.empty() && once.exchange(simdi) != simdi) kayit("kapi: dugum %d anahtari %s", kapi, simdi ? D("kabul etti") : D("kabul etmedi"));
  return simdi ? l : "";
}
// Requests that have had their answer: the node and the number. None is answered or asked about twice, whatever the node goes on listing
static std::mutex kapiYanitKilit;
static std::map<std::string, bool> kapiYanitli;
static std::string kapiAdiNo(const KapiIstek& k) { return std::to_string(k.kapi) + "/" + k.no; }
static bool kapiYanitlandi(const KapiIstek& k) {
  std::lock_guard<std::mutex> l(kapiYanitKilit);
  return kapiYanitli.count(kapiAdiNo(k)) > 0;
}
static const char KAPI_BILINMIYOR[] = "bilinmiyor"; // PROTOCOL.md: it may have been done
// leaves the result (raw JSON written by the wallet program) or the reason of the refusal at the node the request came from
static void kapiBirak(const KapiIstek& k, const std::string& sonucHam, const std::string& red) {
  if (k.no.empty()) return;
  {
    std::lock_guard<std::mutex> l(kapiYanitKilit);
    if (!kapiYanitli.emplace(kapiAdiNo(k), true).second) return;
  }
  const std::string a = kapiAnahtari(k.kapi);
  if (!a.empty())
    kapiIstek(k.kapi, L"POST", L"/wallet-result",
              "{\"anahtar\":" + jsonMetin(a) + ",\"no\":" + jsonMetin(k.no) +
                  (red.empty() ? ",\"sonuc\":" + sonucHam : ",\"red\":" + jsonMetin(red)) + "}");
}
struct KapiTur {
  const char* tur;
  std::vector<const char*> alan;
};
static const std::vector<KapiTur>& kapiTurleri() { // the kinds of jobs and the fields of each; all fields are texts
  static const std::vector<KapiTur> t{{"kimlik", {}}, {"mail-oku", {}}, {"mail-gonder", {"kime", "konu", "metin"}}, {"imzala", {"metin"}}, {"ode", {"kime", "miktar"}}};
  return t;
}
// A site has the name or the address it is reached by, and nothing else (src/chain.rs is_site): it goes into the text that is signed
static bool siteMi(const std::string& s) {
  if (s.empty() || s.size() > 62) return false;
  for (char c : s)
    if (!((c >= 'a' && c <= 'z') || (c >= '0' && c <= '9') || c == '.' || c == '-')) return false;
  return true;
}
// What is signed or sent is byte for byte what was shown. A text that cannot be shown so is refused, never shown approximately
static bool kapiAlanGorunur(const char* ad, const std::string& v) {
  if (!strcmp(ad, "metin")) return aynenGorunur(v, 30000, true);
  if (!strcmp(ad, "konu")) return aynenGorunur(v, 400, false);
  if (!strcmp(ad, "kime")) {
    for (char c : v)
      if (!isalnum((unsigned char)c) && !strchr(".-+/=", c)) return false;
    return v.size() <= 100;
  }
  size_t i = 0; // miktar: 12 or 12.5
  while (i < v.size() && isdigit((unsigned char)v[i])) i++;
  const size_t tam = i;
  if (i < v.size() && v[i] == '.') {
    i++;
    while (i < v.size() && isdigit((unsigned char)v[i])) i++;
    if (i == tam + 1 || i - tam > 9) return false;
  }
  return tam > 0 && tam <= 10 && i == v.size();
}
static std::string& kapiAlani(KapiIstek& k, const char* ad) { return !strcmp(ad, "kime") ? k.kime : !strcmp(ad, "konu") ? k.konu : !strcmp(ad, "metin") ? k.metin : k.miktar; }
// one waiting request (raw) into its fields. false with an empty reason: no request at all; with a reason: refused, nobody is asked
static bool kapiCoz(const std::string& ham, KapiIstek& k, std::string& red) {
  red.clear();
  if (ham.empty() || ham[0] != '{' || !jsonDogru(ham)) return false;
  k.no = jsonCoz(jsonAlan(ham, 0, "no"));
  k.site = jsonCoz(jsonAlan(ham, 0, "site"));
  if (k.no.empty() || k.no.size() > 100) return false;
  for (char c : k.no)
    if (!isalnum((unsigned char)c) && c != '-') return false;
  if (!siteMi(k.site)) {
    red = D("Site adı geçerli bir ad değil. İstek gösterilmeden reddedildi.");
    return false;
  }
  std::map<std::string, std::string> is = jsonAlanlar(jsonAlan(ham, 0, "is"));
  k.tur = jsonCoz(is["is"]);
  for (const KapiTur& t : kapiTurleri())
    if (k.tur == t.tur) {
      for (const char* a : t.alan) {
        const std::string v = is[a];
        if (v.empty() && !strcmp(a, "konu")) continue; // a mail without a subject
        if (v.empty() || v[0] != '"') {
          red = D("Sitenin isteği okunamadı.");
          return false;
        }
        const std::string y = jsonCoz(v);
        if (!y.empty() && !kapiAlanGorunur(a, y)) {
          red = D("Sitenin yazısı olduğu gibi gösterilemiyor (görünmeyen işaretler var ya da çok uzun). İstek gösterilmeden reddedildi.");
          return false;
        }
        kapiAlani(k, a) = y;
      }
      return true;
    }
  red = D("Site bilinmeyen bir iş istedi.");
  return false;
}
// the job for the wallet program: exactly what the window shows, in this program's own words
static std::string kapiIsi(const KapiIstek& k) {
  std::string is = "{\"is\":" + jsonMetin(k.tur);
  for (const KapiTur& t : kapiTurleri())
    if (k.tur == t.tur)
      for (const char* a : t.alan) {
        KapiIstek y = k;
        if (k.tur == "mail-gonder") y.kime = k.adres;
        is += std::string(",\"") + a + "\":" + jsonMetin(kapiAlani(y, a));
      }
  return is + "}";
}
// reads the first request that waits; one that nobody has to be asked about is refused at once
static bool kapiAl(KapiIstek& k) {
  int n = 0;
  const KasaYeri yer = simdikiKasa();
  if (!yer.belli) return false; // it waits until the network is known
  for (const std::string& o : jsonDizi(kapiListe(yer.kapi))) {
    if (++n > 50) break;
    k = KapiIstek{};
    k.kapi = yer.kapi;
    k.yer = yer;
    std::string red;
    const bool olur = kapiCoz(o, k, red);
    if ((!olur && red.empty()) || kapiYanitlandi(k)) continue;
    if (olur) return true;
    kapiBirak(k, "", red);
    kayit("kapi: bir istek gosterilmeden reddedildi");
  }
  return false;
}
static bool aliciBul(const std::string& kime, const KasaYeri& yer, std::string& adres, std::string& neden) {
  DWORD kod = 0;
  const std::string c = cuzdanHam({"resolve", kime}, "", kod, yer), a = kucukYaz(c);
  if (!kod && jj1Dogru(a)) {
    adres = a;
    return true;
  }
  const std::string h = hataSatiri(c);
  neden = h.empty() ? D("Alıcının adresi bulunamadı.") : hataTurkce(h);
  if (neden.rfind("HATA: ", 0) == 0) neden = neden.substr(6);
  return false;
}
// The recipient of a mail is looked up before the window opens: the window shows the full address and the mail goes to that one, whatever the name points to later.
static bool kapiAlici(KapiIstek& k, std::string& red) {
  DWORD kod = 0;
  k.hesapAdresi = kucukYaz(cuzdanHam({"address", std::to_string(k.yer.hesap)}, "", kod, k.yer));
  if (kod || !jj1Dogru(k.hesapAdresi)) k.hesapAdresi.clear();
  if (k.tur != "mail-gonder") return true;
  return aliciBul(k.kime, k.yer, k.adres, red);
}
// does the request still wait at the node? If its time is over the site has been told "no": a payment approved late could make the site ask again and be paid twice
static bool kapiBekliyorMu(const KapiIstek& k) {
  for (const std::string& o : jsonDizi(kapiListe(k.kapi)))
    if (o[0] == '{' && jsonCoz(jsonAlan(o, 0, "no")) == k.no) return true;
  return false;
}
static std::wstring kapiSiteAdi(const std::string& s);
// Has the wallet program do the work. k is a copy: another request that comes meanwhile changes nothing here.
// true: the request is closed and so is the window. false: mesaj is the text in the window; yeniden: the password was wrong, can be tried once more
static bool kapiYap(const KapiIstek k, const std::string& parola, std::string& mesaj, bool& yeniden) {
  yeniden = false;
  std::wstring mk = genis(k.miktar);
  for (wchar_t& h : mk)
    if (h == L'.') h = ondalik();
  std::string is = kapiIsi(k), ek;
  if (kapiYanitlandi(k)) {
    mesaj = D("Bu isteğe zaten cevap verildi. Hiçbir şey yapılmadı.");
    return false;
  }
  auto baskaAg = [&] { // the picture listens to another node now: the wallet of that network must not answer a request of this one
    if (simdikiKasa() == k.yer) return false;
    mesaj = D("Sen onaylarken ağ ya da hesap değişti. Hiçbir şey yapılmadı.");
    kapiBirak(k, "", mesaj);
    return true;
  };
  if (baskaAg()) return false;
  if (k.tur ==
      "ode") { // like everything that sends money: the full terms are shown, the amount is typed again. The wallet gets the approved address, amount and fee, not what the site wrote
    std::vector<std::string> kalan{"send", k.kime, dar(mk)};
    std::wstring neden;
    bool olur = onayAl(kalan, ek, neden, kapiPencere, 0, k.yer, kapiSiteAdi(k.site));
    if (!olur && neden.rfind(D(L"Vazgeçildi"), 0) == 0) {
      kapiBirak(k, "", "reddedildi");
      gunluk("kapi: odeme onaylanmadi");
      return true;
    }
    if (!olur) {
      mesaj = dar(neden);
      if (mesaj.rfind("HATA: ", 0) == 0) mesaj = mesaj.substr(6);
      kapiBirak(k, "", mesaj);
      gunluk("kapi: odeme olmadi");
      return false;
    }
    KapiIstek o = k;
    o.kime = kalan[1];
    o.miktar = kalan[2];
    is = kapiIsi(o);
  }
  { // for every kind, right before the job: if its time is over the site has been told so, and asks again
    bool var = false;
    arkada([&] { var = kapiBekliyorMu(k); });
    if (!var) {
      mesaj = D("Sitenin isteğinin süresi doldu. Hiçbir şey yapılmadı; siteden yeniden iste.");
      kapiBirak(k, "", mesaj);
      gunluk("kapi: istegin suresi dolmus");
      return false;
    }
  }
  // From the yes on nothing is read from what the picture knows by now: the job goes to the wallet that was shown
  DWORD kod;
  std::string gir = cuzdanGirdi({"gateway-job", is, k.site}, parola, ek, k.yer);
  Silen girSil(gir);
  const ParaYolda yolda(k.tur == "ode");
  std::string c = cuzdanYap(gir, kod), sonuc, hata, sebep;
  size_t i = 0;
  while (i < c.size()) {
    size_t j = c.find('\n', i);
    if (j == std::string::npos) j = c.size();
    std::string l = c.substr(i, j - i);
    while (!l.empty() && (l.back() == '\r' || l.back() == ' ')) l.pop_back();
    i = j + 1;
    if (l.rfind("ERROR: ", 0) == 0) hata = l.substr(7);
    else if (kod >= 998 && l.rfind("HATA: ", 0) == 0) sebep = l.substr(6); // our own words (calistirIs), not the wallet program's
    else if (!l.empty() && l[0] == '{') sonuc = l;
  }
  if (kod == 0 && !sonuc.empty()) {
    kapiBirak(k, sonuc, "");
    gunluk("kapi: %s yapildi", k.tur.c_str());
    return true;
  }
  // It was at work and nothing says how it ended: the money or the mail may be on its way. The site hears exactly that, and the window stays
  if ((k.tur == "ode" || k.tur == "mail-gonder") && (kod == 998 || hata.rfind("NOT KNOWN: ", 0) == 0 || (hata.empty() && sebep.empty()))) {
    mesaj = k.tur == "ode" ? D("Ödemenin gidip gitmediği bilinmiyor. Yeniden ödemeden önce Hareketler'e bak; siteye de “bilinmiyor” denildi.")
                           : D("Mailin gidip gitmediği bilinmiyor. Siteye de “bilinmiyor” denildi.");
    kapiBirak(k, "", KAPI_BILINMIYOR);
    gunluk("kapi: %s: bilinmiyor", k.tur.c_str());
    return false;
  }
  if (!hata.empty()) sebep = hataTurkce(hata);
  else if (sebep.empty()) sebep = D("Cüzdan programı cevap vermedi.");
  mesaj = sebep;
  if (hata == "wrong password") {
    yeniden = true;
    return false;
  }
  kapiBirak(k, "", sebep);
  gunluk("kapi: %s olmadi", k.tur.c_str());
  return true;
}
static void kapiDongu() { // once a second: does a request of a site wait? If so the main window is told
  static std::string son; // stays when the loop begins again after an error
  while (calisiyor) {
    Sleep(1000);
    if (!agVar || kapiBekliyor) continue;
    KapiIstek k;
    if (!kapiAl(k) || k.no == son) continue;
    son = k.no;
    if (std::string red; !kapiAlici(k, red)) {
      kapiBirak(k, "", red);
      continue;
    }
    {
      std::lock_guard<std::mutex> kl(kapiKilit);
      kapiSiradaki = k;
    }
    kapiBekliyor = true;
    PostMessageW(ana, WM_APP + 4, 0, 0);
  }
}
static std::wstring kapiSiteAdi(const std::string& s) { return siteMi(s) ? genis(s) : std::wstring(L"?"); } // in full: it is part of what is signed
// check build: does the waiting requests for "saniye" seconds without a window, with a throwaway wallet and its password (end-to-end trial). Not for a real wallet.
static int kapiDene(int saniye, const std::string& parola) {
  if (denemeKasa.empty() && agKlasor.empty()) return 2;
  surekli("ag", agDongu); // a payment has to know which network this is
  for (int i = 0; i < 30 && !agVar; i++) Sleep(100);
  DWORD bit = GetTickCount() + (DWORD)saniye * 1000;
  std::string son;
  while (GetTickCount() < bit) {
    KapiIstek k;
    if (kapiAl(k) && k.no != son) {
      son = k.no;
      std::string m;
      bool y;
      if (!kapiAlici(k, m) || !kapiYap(k, parola, m, y)) kapiBirak(k, "", m);
    }
    Sleep(300);
  }
  return 0;
}
