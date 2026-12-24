// ---- "Ağın durumu" (state of the network): all notes of the node in their long form. Opened from the menu or from the note at the bottom of a room.
enum { KD_TAMAM = 451, KD_KOPYA, KD_DEVAM, KD_AG };
static void durumAc(int bas);
struct DurumYer {
  float kisa, kisaYuk, uzun, uzunYuk, komut, komutYuk;
};
static Panel durumPan;
static HWND durumPencere = nullptr;
static std::vector<AgNot> durumNot;
static std::wstring durumUst;
static int durumKalan = 0, durumBas = 0;
static std::vector<DurumYer> durumYer;
static std::wstring durumAd; // title of the window: name of the network it listens to
static void durumCizim(Panel& P, Gdiplus::Graphics& g) {
  Gdiplus::FontFamily aile(L"Segoe UI"), sabitYazi(L"Consolas");
  Gdiplus::SolidBrush soluk(Gdiplus::Color(176, 255, 255, 255)), beyaz(Gdiplus::Color(255, 255, 255, 255)), koyu(Gdiplus::Color(96, 10, 4, 24));
  Gdiplus::StringFormat sf;
  auto F = [&](float v) { return (float)pw(P, v); };
  Gdiplus::Font fUst(&aile, F(15), Gdiplus::FontStyleRegular, Gdiplus::UnitPixel), fKisa(&aile, F(18), Gdiplus::FontStyleRegular, Gdiplus::UnitPixel),
      fKomut(&sabitYazi, F(14), Gdiplus::FontStyleRegular, Gdiplus::UnitPixel);
  const float* c = R4[P.renk];
  Gdiplus::Pen halka(
      Gdiplus::Color(255, (BYTE)(c[0] + (255 - c[0]) * 0.55f), (BYTE)(c[1] + (255 - c[1]) * 0.55f), (BYTE)(c[2] + (255 - c[2]) * 0.55f)),
      std::max(1.f, 1.8f * P.s));
  panelBaslik(P, g, D(L"JJ AĞI"), durumAd);
  g.DrawString(durumUst.c_str(), -1, &fUst, Gdiplus::RectF(F(56), F(142), F(608), F(26)), &sf, &soluk);
  for (size_t i = 0; i < durumNot.size() && i < durumYer.size(); i++) {
    const DurumYer& y = durumYer[i];
    g.DrawEllipse(&halka, F(58), F(y.kisa + 8), F(9), F(9));
    g.DrawString(durumNot[i].kisa.c_str(), -1, &fKisa, Gdiplus::RectF(F(80), F(y.kisa), F(584), F(y.kisaYuk + 4)), &sf, &beyaz);
    g.DrawString(durumNot[i].uzun.c_str(), -1, &fUst, Gdiplus::RectF(F(81), F(y.uzun), F(583), F(y.uzunYuk + 4)), &sf, &soluk);
    if (y.komutYuk > 0) {
      Gdiplus::GraphicsPath yol;
      yuvarlak(yol, Gdiplus::RectF(F(83), F(y.komut), F(581), F(y.komutYuk + 22)), F(10));
      g.FillPath(&koyu, &yol);
      g.DrawString(durumNot[i].komut.c_str(), -1, &fKomut, Gdiplus::RectF(F(94), F(y.komut + 11), F(560), F(y.komutYuk + 4)), &sf, &beyaz);
    }
  }
}
static void panoyaKoy(HWND h, const std::wstring& y) {
  HGLOBAL b = GlobalAlloc(GMEM_MOVEABLE, (y.size() + 1) * sizeof(wchar_t));
  if (!b) return;
  memcpy(GlobalLock(b), y.c_str(), (y.size() + 1) * sizeof(wchar_t));
  GlobalUnlock(b);
  if (!OpenClipboard(h)) {
    GlobalFree(b);
    return;
  }
  EmptyClipboard();
  if (!SetClipboardData(CF_UNICODETEXT, b)) GlobalFree(b);
  CloseClipboard();
}
// The user has seen the summary of this folder and said yes: jjnet writes that down in its own list (src/own_folders.rs)
// The yes is for the summary that was shown: jjnet refuses if the folder is another one by now. Called from where the yes was pressed, and nowhere else
struct KlasorOzet {
  std::wstring yazi;
  std::string ozet; // digest of all that decides what the node will do. Empty: there is a text to show, and no yes to it that would let the node start
  bool butun = false; // it holds a node's own files, and the text says so
};
// kendi: the summary said that the folder holds a whole node with its own files, and the user says that it is their own
static bool klasorSoruldu(const std::wstring& y, const std::string& gosterilen, bool kendi = false) {
  if (gosterilen.empty()) return false;
  DWORD kod = 1;
  std::vector<std::wstring> k{L"folder-yes", y, genis(gosterilen)};
  if (kendi) k.push_back(L"own");
  calistir(jjnetKomutu(k), "", kod);
  return !kod && !klasorKimin(y).empty();
}
// the folder of a node started by hand is written once into nodes.json (the list jjnet's setup writes too). Returns the sentence for the user
static std::wstring klasorEkle(std::wstring y, const std::string& gosterilen, bool& oldu) {
  oldu = false;
  while (y.size() > 3 && y.back() == L'\\') y.pop_back();
  if (!yerelKlasor(y)) return D(L"Bu klasör bu bilgisayarın diskinde değil. Yalnız buradaki bir klasör eklenebilir.");
  if (baglanti(y)) return D(L"Bu klasör başka bir yere giden bir bağlantı. Gösterdiği klasörün kendisini seç.");
  const std::string kural = jsonDosya(y + L"\\rules.json");
  if (kural.empty() || kural[0] != '{') return D(L"Bu klasörde bir JJ düğümü yok. Düğümün rules.json dosyasının durduğu klasörü seç.");
  std::wstring kok = agKlasor;
  if (kok.empty()) {
    kok = kasaDosyasi();
    if (kok.empty()) return D(L"Liste yazılamadı, hiçbir şey değişmedi.");
    kok = kok.substr(0, kok.find_last_of(L'\\'));
  }
  const std::wstring dosya = kok + L"\\nodes.json", yeni = dosya + L".yeni";
  const std::string e = jsonDosya(dosya);
  if ((e.empty() && GetFileAttributesW(dosya.c_str()) != INVALID_FILE_ATTRIBUTES) || (!e.empty() && e[0] != '['))
    return D(L"Klasör listesi (nodes.json) okunamıyor. Üstüne yazılmadı, hiçbir şey değişmedi.");
  std::string l = "[";
  for (const std::string& x : jsonDizi(e)) {
    if (ham(jsonCoz(x)) == Ham(y)) {
      oldu = true;
      klasorSoruldu(y, gosterilen);
      return D(L"Bu klasör zaten listede.");
    }
    l += (l.size() > 1 ? "," : "") + x;
  }
  l += (l.size() > 1 ? "," : "") + jsonMetin(dar(y)) + "]\n";
  FILE* f = _wfopen(yeni.c_str(), L"wb");
  bool tamam = f && fwrite(l.data(), 1, l.size(), f) == l.size();
  if (f && fclose(f)) tamam = false;
  if (!tamam || !MoveFileExW(yeni.c_str(), dosya.c_str(), MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH)) {
    DeleteFileW(yeni.c_str());
    return D(L"Liste yazılamadı, hiçbir şey değişmedi.");
  }
  oldu = true;
  if (!gosterilen.empty() && !klasorSoruldu(y, gosterilen)) kayit("ag listesi: klasor eklendi, ama izin yazilamadi; acilirken yeniden sorulur");
  kayit("ag listesi: klasor eklendi");
  return D(L"Klasör eklendi.");
}
// What the node of a folder will do when it is started, as the node itself reads the folder (`jjnet folder`). The folder can come from somebody else, and it decides who is paid for what
// this computer mines: shown before it is added or started. Empty: the folder cannot be read, and then neither happens. bilinen: the networks known here, read once for this summary
static std::wstring yerKoy(std::wstring s, const std::wstring& v);
// ekle: it is to be put into the list. A folder from somebody else brings rules, options and a chain, and nothing else:
// with a node's own files in it, it is not started from here, unless its place is in jjnet's list already
static KlasorOzet klasorOzeti(const std::wstring& y, const std::vector<AgSecenek>& bilinen, bool ekle) {
  const std::string b = klasorBilgisi(y, true);
  if (b.empty()) return {};
  auto al = [&](const char* a, size_t en) { return genis(jsonCoz(jsonAlan(b, 0, a)), en); };
  const std::wstring ag = al("network", 40), odul = al("reward", 80), es = al("peers", 400), kapi = al("port", 10), ozet = al("rulesHash", 64), yok = D(L"yazılı değil");
  const std::string kim = jsonCoz(jsonAlan(b, 0, "rewardKey")), nokta = jsonAlan(b, 0, "checkpoint"), ad = jsonCoz(jsonAlan(b, 0, "network"));
  const bool kazar = jsonAlan(b, 0, "mines") != "false";
  const long long blokSayi = jsonTam(jsonAlan(b, 0, "chainBlocks"));
  std::wstring tohum;
  for (const std::string& t : jsonDizi(jsonAlan(b, 0, "seeds"))) tohum += (tohum.empty() ? L"" : L", ") + genis(jsonCoz(t), 100);
  tohum = kisalt(tohum, 400);
  // the name of a network that is known here, with other rules: another network that borrows the name
  bool baska = jsonAlan(b, 0, "otherRules") == "true";
  if (!ad.empty() && !ozet.empty())
    for (const AgSecenek& a : bilinen) baska = baska || (a.ad == ad && !a.ozet.empty() && a.ozet != jsonCoz(jsonAlan(b, 0, "rulesHash")));
  const bool bizim = harfRakam(b, "whose") == "setup"; // only then does its own word about where the chain begins count (dugumBaslat)
  std::wstring fazla;
  const std::vector<std::string> dosyalar = jsonDizi(jsonAlan(b, 0, "more"));
  for (size_t i = 0; i < dosyalar.size() && i < 5; i++) fazla += std::wstring(L"\n") + L'"' + genis(jsonCoz(dosyalar[i]), 40) + L'"'; // each on a line of its own: a name can be any text, and must not read as part of the sentence
  if (dosyalar.size() > 5) fazla += L"\n" + yerKoy(D(L"ve {1} tane daha"), std::to_wstring(dosyalar.size() - 5));
  const bool butun = !dosyalar.empty() && harfRakam(b, "whose").empty(), tanidik = jsonAlan(b, 0, "known") == "true";
  const std::wstring acilmaz =
      butun && !tanidik ? yerKoy(D(L"Bu klasörde bir düğümün kendi dosyaları var:{1}\n\nBaşkasından gelen bir klasörde bunlar olmamalı; bu yüzden düğümü buradan açılmaz. Kendi düğümünse bunu komut satırında bir kez söyle:\n\njjnet folder --data <klasör>\njjnet folder-yes <klasör> <digest> own"), fazla) : L"";
  if (!acilmaz.empty() && !ekle) return {acilmaz, "", true};
  const std::wstring yazi =
         D(L"Bu klasördeki düğüm açılırsa:\n\nAğ: ") + (ag.empty() ? std::wstring(D(L"adı yok")) : ag) + D(L"\nKuralların özeti: ") + (ozet.empty() ? yok : ozet) +
         (baska ? D(L"\nDİKKAT: Bu ad, bilinen bir ağın adı; ama kuralları o ağınki değil. Bu başka bir ağ.") : L"") + D(L"\nKapı: ") + (kapi.empty() ? yok : kapi) + D(L"\nKazma: ") +
         (kazar ? D(L"açık") : D(L"kapalı")) + D(L"\nKazılan JJ'lerin gideceği adres: ") + (odul.empty() ? std::wstring(D(L"ilk açılışta bu klasörde oluşturulur")) : odul) +
         D(L"\nBağlanacağı bilgisayarlar: ") + (es.empty() ? yok : es) + D(L"\nAğın kendi bilgisayarları: ") + (tohum.empty() ? yok : tohum) + D(L"\nZincirin başlangıcı: ") +
         (!bizim ? std::wstring(D(L"klasörde yazan sayılmaz. Programın bildiği bir ağsa imzalı bir başlangıç bloğu gerekir; değilse zincir, bağlanılan bilgisayarlara güvenilerek alınır"))
          : !nokta.empty() && nokta[0] == '{'                ? yerKoy(D(L"{1}. blok, "), genis(jsonAlan(nokta, 0, "height"), 20)) + genis(jsonCoz(jsonAlan(nokta, 0, "hash")), 64)
          : jsonAlan(b, 0, "fromGenesis") == "true" ? std::wstring(D(L"ilk blok; zincir, bağlanılan bilgisayarlara güvenilerek alınır"))
                                                    : yok) +
         (blokSayi > 0 ? L"\n" + yerKoy(D(L"Bu klasör kendi zincirini getiriyor: {1} blok. Onu kimin hazırladığı bilinemez."), std::to_wstring(blokSayi)) : L"") +
         (!kazar          ? L""
          : kim == "folder" ? D(L"\n\nDİKKAT: Bu adresin anahtarı klasörün içinde geldi. Klasörü hazırlayan kişide de vardır; bu bilgisayarın kazdığı JJ'leri o kişi harcayabilir.")
          : kim == "named"  ? D(L"\n\nDİKKAT: Bu adres senin değilse bu bilgisayarın kazdığı JJ'ler başkasına gider.")
                            : L"") +
         (butun && tanidik ? yerKoy(D(L"\n\nDİKKAT: Bu klasörde bütün bir düğüm var, kendi dosyalarıyla:{1}\n\nYalnız bu senin kendi düğümünse evet de."), fazla) : L"") +
         (!acilmaz.empty() ? L"\n\n" + acilmaz + D(L"\n\nKlasör senin kendi düğümünse listeye eklenebilir: onu elle açtığında buradan yönetirsin. Eklensin mi?")
          : ekle ? D(L"\n\nBu klasörü sen kurmadıysan ekleme. Listeye eklensin mi?") : D(L"\n\nBu klasörü bu program kurmadı. Sen de kurmadıysan açma. Düğümü açılsın mı?"));
  return {yazi, acilmaz.empty() ? harfRakam(b, "digest") : "", butun};
}
static std::vector<AgSecenek> bilinenAglar() {
  std::lock_guard<std::mutex> k(agListeKilit);
  return agListe;
}
static int denemeEvet = -1; // check build: the answer to the question below
// May the node of this folder be started? If this program did not make it and nobody was asked yet: the summary and the question now
static bool klasorIzni(const std::wstring& y, bool* acilmaz) {
  KlasorOzet o;
  const std::wstring& ozet = o.yazi;
  bool var = false;
  arkada([&] {
    var = !klasorKimin(y).empty();
    if (!var) o = klasorOzeti(y, bilinenAglar(), false);
  });
  if (var) return true;
  if (ozet.empty()) {
    bilgi(D(L"Bu klasör okunamadı ya da içinde bir JJ düğümü yok. Hiçbir şey değişmedi."));
    return false;
  }
  if (o.ozet.empty()) { // nothing to say yes to
    if (acilmaz) *acilmaz = true;
    if (denetim) gunluk("klasor acilmaz: %s", dar(ozet).c_str());
    bilgi(ozet);
    return false;
  }
  if (denetim) gunluk("klasor soruldu: %s", dar(ozet).c_str());
  const bool evet = denetim ? denemeEvet == 1 : MessageBoxW(ana, ozet.c_str(), L"JJ", MB_YESNO | MB_ICONQUESTION | MB_DEFBUTTON2 | MB_TOPMOST | MB_SETFOREGROUND) == IDYES;
  if (!evet) return false;
  bool yazildi = false;
  arkada([&] { yazildi = klasorSoruldu(y, o.ozet, o.butun); });
  if (!yazildi) bilgi(D(L"Cevabın yazılamadı ya da klasör bu arada değişti. Hiçbir şey yapılmadı; yeniden dene."));
  return yazildi;
}
static std::wstring klasorSor(HWND h) {
  std::wstring y;
  IFileOpenDialog* d = nullptr;
  if (FAILED(CoCreateInstance(CLSID_FileOpenDialog, nullptr, CLSCTX_INPROC_SERVER, IID_PPV_ARGS(&d)))) return y;
  DWORD o = 0;
  d->GetOptions(&o);
  d->SetOptions(o | FOS_PICKFOLDERS | FOS_FORCEFILESYSTEM | FOS_DONTADDTORECENT);
  d->SetTitle(D(L"JJ düğümünün klasörü"));
  IShellItem* s = nullptr;
  if (SUCCEEDED(d->Show(h)) && SUCCEEDED(d->GetResult(&s))) {
    wchar_t* t = nullptr;
    if (SUCCEEDED(s->GetDisplayName(SIGDN_FILESYSPATH, &t))) {
      y = t;
      CoTaskMemFree(t);
    }
    s->Release();
  }
  d->Release();
  return y;
}
static void agSecMenusu(HWND h, HWND dugme) {
  const std::vector<AgSecenek> aglar = bilinenAglar();
  HMENU m = CreatePopupMenu();
  for (size_t i = 0; i < aglar.size() && i < 20; i++) {
    const AgSecenek& a = aglar[i];
    const std::wstring y = agAdi(a) + (a.deneme ? D(L" · deneme ağı, para değeri yok") : L"") +
                           (a.acik ? a.maden == 1 ? D(L" · kazıyor") : L"" : D(L" · kapalı, seçince açılır"));
    menuEkle(m, MF_STRING | (a.kapi == agKapi ? MF_CHECKED : 0), 1 + i, y.c_str());
  }
  if (aglar.empty()) menuEkle(m, MF_STRING | MF_GRAYED, 0, D(L"Bu bilgisayarda JJ düğümü bulunamadı"));
  menuEkle(m, MF_SEPARATOR, 0, nullptr);
  menuEkle(m, MF_STRING, 900, D(L"Klasör ekle…"));
  RECT r;
  GetWindowRect(dugme, &r);
  const int c = TrackPopupMenu(m, TPM_RETURNCMD | TPM_LEFTALIGN | TPM_BOTTOMALIGN, r.left, r.top, 0, h, nullptr);
  DestroyMenu(m);
  if (c == 900) {
    const std::wstring y = klasorSor(h);
    if (y.empty()) return;
    if (yerelKlasor(y) && baglanti(y)) {
      bilgi(D(L"Bu klasör başka bir yere giden bir bağlantı. Gösterdiği klasörün kendisini seç."));
      return;
    }
    bool oldu = false;
    KlasorOzet o;
    const std::wstring& ozet = o.yazi;
    if (yerelKlasor(y)) arkada([&] { o = klasorOzeti(y, aglar, true); });
    if (ozet.empty()) {
      bilgi(D(L"Bu klasör okunamadı ya da içinde bir JJ düğümü yok. Hiçbir şey değişmedi."));
      return;
    }
    if (MessageBoxW(h, ozet.c_str(), L"JJ", MB_YESNO | MB_ICONQUESTION | MB_DEFBUTTON2 | MB_TOPMOST | MB_SETFOREGROUND) != IDYES)
      return;
    std::wstring soz = klasorEkle(y, o.ozet, oldu);
    if (oldu) {
      arkada([] { agListeBak(); });
      bool esti = false;
      for (const AgSecenek& a : bilinenAglar()) esti = esti || (a.acik && a.klasor == Ham(y));
      soz += esti ? D(L" Bu düğümün kazmasını ve site isteklerini artık buradan yönetebilirsin.")
                  : D(L" Çalışan bir düğümle eşleşmedi. Düğüm kapalıysa aç; aynı ağdan iki klasör varsa hangisi olduğu bilinemez.");
    }
    bilgi(soz);
    return;
  }
  if (c > 0 && (size_t)c <= aglar.size()) agGec(aglar[c - 1]);
}
static LRESULT CALLBACK durumIslem(HWND h, UINT m, WPARAM w, LPARAM l) {
  LRESULT s;
  if (panelOrtak(durumPan, h, m, w, l, s)) return s;
  switch (m) {
  case DM_GETDEFID: return MAKELONG(KD_TAMAM, DC_HASDEFID);
  case WM_COMMAND:
    if (LOWORD(w) == KD_AG) agSecMenusu(h, (HWND)l);
    else if (LOWORD(w) == KD_KOPYA) {
      for (const AgNot& n : durumNot)
        if (!n.komut.empty()) {
          panoyaKoy(h, n.komut);
          SetWindowTextW((HWND)l, D(L"Kopyalandı"));
          InvalidateRect((HWND)l, nullptr, FALSE);
          break;
        }
    } else if (LOWORD(w) == KD_DEVAM) durumAc(durumKalan > 0 ? durumBas + (int)durumYer.size() : 0);
    else if (LOWORD(w) == KD_TAMAM || LOWORD(w) == IDCANCEL) DestroyWindow(h);
    return 0;
  case WM_CLOSE: DestroyWindow(h); return 0;
  case WM_DESTROY:
    durumPencere = nullptr;
    panelKapat(durumPan);
    return 0;
  }
  return DefWindowProcW(h, m, w, l);
}
static void durumPenceresiAc() { durumAc(0); }
static void durumAc(int bas) { // bas: the first note to show (if they do not all fit into a window the button "n not daha" shows the rest)
  if (durumPencere) DestroyWindow(durumPencere); // asked for again while open: opens with the present state
  std::string surum;
  {
    std::lock_guard<std::mutex> k(agKilit);
    durumNot = agNotlar;
    surum = agSurum;
  }
  if (bas < 0 || bas >= (int)durumNot.size()) bas = 0;
  durumBas = bas;
  durumNot.erase(durumNot.begin(), durumNot.begin() + bas);
  durumYer.clear();
  durumKalan = 0;
  bool komut = false;
  bool deneme = false;
  durumAd = demo ? D(L"Gösteri") : D(L"Ağın durumu");
  {
    std::lock_guard<std::mutex> k(agListeKilit);
    for (const AgSecenek& a : agListe)
      if (a.kapi == agKapi) {
        durumAd = agAdi(a);
        deneme = a.deneme;
      }
  }
  if (demo) {
    durumUst = D(L"Olaylar ve sayılar gerçek değil");
    durumNot.assign(1, {D(L"Bu bir gösteri."), D(L"Resim hiçbir ağa bağlı değil. Gerçek ağ için programı seçeneksiz aç."), L""});
  } else if (agVar) {
    durumUst = D(L"Blok ") + std::to_wstring(agBoy) + (agKilitBoy > 0 ? D(L"   \u00B7   kesinleşen ") + std::to_wstring(agKilitBoy) : L"") +
               (surum.empty() ? L"" : D(L"   \u00B7   sürüm ") + genis(surum));
    if (bas == 0) {
      std::wstring k2, u2;
      saglik(k2, u2);
      durumNot.insert(durumNot.begin(), {k2 + L".", (u2.empty() ? L"" : u2 + L" ") + (durumNot.empty() ? D(L"Düğümün bir uyarısı yok.") : L""), L""});
    }
  } else {
    durumUst = agAciliyor ? D(L"Düğüm açılıyor") : D(L"Düğüm çalışmıyor");
    if (durumNot.empty())
      durumNot.push_back(agAciliyor
                             ? AgNot{D(L"Zincir okunuyor."), D(L"Bu birkaç dakika sürebilir. Düğüm hazır olunca bakiyen ve isimlerin görünür."), L""}
                             : AgNot{D(L"Düğüme ulaşılamıyor."), D(L"JJ ağı bu bilgisayarda çalışmıyor. Başlat menüsündeki JJ ile aç."), L""});
  }
  if (!demo && bas == 0) {
    static std::wstring kayit;
    if (kayit.empty()) {
      DWORD kod = 0;
      const std::string c = calistir(jjnetKomutu({L"--version"}), "", kod);
      const size_t i = c.find("commit ");
      std::string sv = c.rfind("jjnet ", 0) == 0 ? c.substr(6, c.find(' ', 6) - 6) : "", ks = i == std::string::npos ? "" : c.substr(i + 7, 10);
      if (ks.find_first_not_of("0123456789abcdef") != std::string::npos) ks.clear();
      if (!kod && !sv.empty() && sv.size() < 20) kayit = L"jjnet " + genis(sv) + (ks.empty() ? L"" : D(L", kayıt ") + genis(ks));
    }
    if (!kayit.empty()) durumUst += D(L"   \u00B7   yanındaki ") + kayit;
  }
  if (deneme && bas == 0) durumNot.insert(durumNot.begin(), {D(L"Bu bir deneme ağı."), D(L"Buradaki JJ'lerin para değeri yok."), L""});
  float y = 190;
  {
    POINT f;
    GetCursorPos(&f);
    MONITORINFO mi{};
    mi.cbSize = sizeof mi;
    GetMonitorInfoW(MonitorFromPoint(f, MONITOR_DEFAULTTOPRIMARY), &mi);
    const float olcek = std::clamp(std::min((mi.rcMonitor.right - mi.rcMonitor.left) / 1920.f, (mi.rcMonitor.bottom - mi.rcMonitor.top) / 1080.f),
                                   0.5f, 2.4f),
                enCok = (mi.rcWork.bottom - mi.rcWork.top - 16) / olcek -
                        160; // the texts are measured; of the notes that do not fit the screen only the number is written
    HDC dc = CreateCompatibleDC(nullptr);
    {
      Gdiplus::Graphics g(dc);
      g.SetTextRenderingHint(Gdiplus::TextRenderingHintAntiAliasGridFit);
      Gdiplus::FontFamily aile(L"Segoe UI"), sabitYazi(L"Consolas");
      Gdiplus::Font fUzun(&aile, 15 * olcek, Gdiplus::FontStyleRegular, Gdiplus::UnitPixel),
          fKisa(&aile, 18 * olcek, Gdiplus::FontStyleRegular, Gdiplus::UnitPixel),
          fKomut(&sabitYazi, 14 * olcek, Gdiplus::FontStyleRegular, Gdiplus::UnitPixel);
      auto boy = [&](const std::wstring& t, const Gdiplus::Font& fn, float gen) {
        Gdiplus::RectF o;
        g.MeasureString(t.c_str(), -1, &fn, Gdiplus::RectF(0, 0, gen * olcek, 4000), &o);
        return ceilf(o.Height / olcek) + 1;
      };
      for (size_t i = 0; i < durumNot.size(); i++) {
        const AgNot& n = durumNot[i];
        DurumYer d{};
        d.kisa = y;
        d.kisaYuk = boy(n.kisa, fKisa, 580);
        d.uzun = y + d.kisaYuk + 3;
        d.uzunYuk = boy(n.uzun, fUzun, 579);
        float alt = d.uzun + d.uzunYuk;
        if (!n.komut.empty()) {
          d.komut = alt + 10;
          d.komutYuk = boy(n.komut, fKomut, 556);
          alt = d.komut + d.komutYuk + 22;
        }
        if (i && alt > enCok) {
          durumKalan = (int)(durumNot.size() - i);
          break;
        }
        if (!n.komut.empty()) komut = true;
        durumYer.push_back(d);
        y = alt + 20;
      }
    }
    DeleteDC(dc);
  }
  const float dugmeY = y + 12;
  if (!panelAc(durumPan, L"JJDurum", korunan<durumIslem>, D(L"JJ: ağın durumu"), 720, dugmeY + 52 + 50, ozPencere ? ozRenk : 0, durumCizim)) return;
  durumPencere = durumPan.p;
  HWND t = panelDugme(durumPan, D(L"Tamam"), KD_TAMAM, 1, 56, dugmeY, 150, 52);
  if (komut) panelDugme(durumPan, D(L"Komutu kopyala"), KD_KOPYA, 0, 224, dugmeY, 190, 52);
  else if (durumKalan > 0 || bas > 0)
    panelDugme(durumPan, durumKalan > 0 ? (std::to_wstring(durumKalan) + D(L" not daha")).c_str() : D(L"Başa dön"), KD_DEVAM, 0, 224, dugmeY, 170,
               52);
  if (!demo) panelDugme(durumPan, D(L"Ağ seç"), KD_AG, 0, 514, dugmeY, 150, 52);
  panelCiz(durumPan);
  panelGoster(durumPan);
  if (!denemeKay) SetFocus(t);
}
