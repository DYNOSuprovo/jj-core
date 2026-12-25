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
static float durumUstYuk = 22; // height of the line below the title: two lines if it is long
static std::vector<DurumYer> durumYer;
static std::wstring durumAd; // title of the window: name of the network it listens to
static void durumCizim(Panel& P, Gdiplus::Graphics& g) {
  Gdiplus::FontFamily aile(L"Segoe UI"), sabitYazi(L"Consolas");
  Gdiplus::SolidBrush soluk(Gdiplus::Color(212, 255, 255, 255)), beyaz(Gdiplus::Color(255, 255, 255, 255)), koyu(Gdiplus::Color(96, 10, 4, 24));
  Gdiplus::StringFormat sf;
  auto F = [&](float v) { return (float)pw(P, v); };
  Gdiplus::Font fUst(&aile, F(15), Gdiplus::FontStyleRegular, Gdiplus::UnitPixel), fKisa(&aile, F(18), Gdiplus::FontStyleRegular, Gdiplus::UnitPixel),
      fKomut(&sabitYazi, F(14), Gdiplus::FontStyleRegular, Gdiplus::UnitPixel);
  const float* c = R4[P.renk];
  Gdiplus::Pen halka(
      Gdiplus::Color(255, (BYTE)(c[0] + (255 - c[0]) * 0.55f), (BYTE)(c[1] + (255 - c[1]) * 0.55f), (BYTE)(c[2] + (255 - c[2]) * 0.55f)),
      std::max(1.f, 1.8f * P.s));
  panelBaslik(P, g, D(L"JJ AĞI"), durumAd);
  g.DrawString(durumUst.c_str(), -1, &fUst, Gdiplus::RectF(F(56), F(142), F(608), F(durumUstYuk + 4)), &sf, &soluk);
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
  const std::wstring ag = al("network", 40), odul = al("reward", 80), kapi = al("port", 10), ozet = al("rulesHash", 64), yok = D(L"yazılı değil");
  const std::string kim = jsonCoz(jsonAlan(b, 0, "rewardKey")), nokta = jsonAlan(b, 0, "checkpoint"), ad = jsonCoz(jsonAlan(b, 0, "network"));
  const bool kazar = jsonAlan(b, 0, "mines") != "false";
  const long long blokSayi = jsonTam(jsonAlan(b, 0, "chainBlocks"));
  // whole addresses, and how many are not shown; what is no address of a computer does not come here and is counted. The node calls none of those
  auto kisiler = [&](const std::vector<std::string>& l, const char* olmayan) {
    std::wstring s;
    size_t i = 0;
    for (; i < l.size() && (!i || s.size() + l[i].size() < 400); i++) s += (i ? L", " : L"") + genis(l[i], 300);
    if (i < l.size()) s += L", " + yerKoy(D(L"ve {1} tane daha"), std::to_wstring(l.size() - i));
    if (const long long n = jsonTam(jsonAlan(b, 0, olmayan)); n > 0) s += (s.empty() ? L"" : L" ") + yerKoy(D(L"({1} tanesi adres değil)"), std::to_wstring(n));
    return s;
  };
  std::vector<std::string> esler, tohumlar;
  const std::string esYazi = jsonCoz(jsonAlan(b, 0, "peers"));
  for (size_t i = 0, j; i < esYazi.size(); i = j + 2) {
    j = std::min(esYazi.find(", ", i), esYazi.size());
    esler.push_back(esYazi.substr(i, j - i));
  }
  for (const std::string& t : jsonDizi(jsonAlan(b, 0, "seeds"))) tohumlar.push_back(jsonCoz(t));
  const std::wstring es = kisiler(esler, "peersInvalid"), tohum = kisiler(tohumlar, "seedsInvalid");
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
// ---- a question or a word about a network, in a window of our own: the whole text stands in a box, and the yes works only when its end was on the screen. Enter, Esc and closing mean no.
// Waits and returns the answer. evet: the word on the button of the yes; null: there is nothing to say yes to, only "Tamam"
enum { KS_HAYIR = 471, KS_EVET };
static Panel sorPan;
static HWND sorPencere = nullptr, sorEvet = nullptr, sorKapali = nullptr;
static bool sorCevap = false, sorOkundu = false;
static const wchar_t* sorBaslik = L"";
static const wchar_t* sorEvetYazi = nullptr;
static float sorYuk = 0, sorTam = 0, sorKay = 0; // height of the box in units; height of the whole text and how far it was moved, in pixels
static std::wstring sorYazi;
static void sorBak();
static std::wstring sorSonra; // came while another one stood open
static int sorTeker = 0; // of the wheel: what was not a whole line yet
static bool sorVar() { return sorPencere != nullptr; }
static bool sorAcik() { return sorPencere && sorEvetYazi; } // a question stands open, not only a word
static float sorKutu() { return (float)pw(sorPan, sorYuk); }
static bool sorSonda() { return sorKay + sorKutu() >= sorTam; }
static void sorKaydir(int satir) {
  const float en = (float)pyazi(sorPan, 16) * 1.33f;
  sorKay = std::clamp(sorKay + satir * en, 0.f, std::max(0.f, sorTam - sorKutu()));
  sorBak();
  panelCiz(sorPan);
  InvalidateRect(sorPencere, nullptr, FALSE);
}
static void sorCizim(Panel& P, Gdiplus::Graphics& g) {
  auto F = [&](float v) { return (float)pw(P, v); };
  panelBaslik(P, g, sorEvetYazi ? D(L"JJ AĞI") : L"JJ", sorBaslik);
  Gdiplus::GraphicsPath yol;
  yuvarlak(yol, Gdiplus::RectF(F(56), F(146), F(608), F(sorYuk + 20)), F(10));
  Gdiplus::Pen c(Gdiplus::Color(58, 255, 255, 255), 1.f);
  g.DrawPath(&c, &yol);
  Gdiplus::FontFamily aile(L"Segoe UI");
  { // drawn like every other text and not in a field: a field of that many lines did not always show its last ones
    const Gdiplus::RectF kutu(F(76), F(156), F(568), sorKutu());
    Gdiplus::SolidBrush beyaz(Gdiplus::Color(255, 255, 255, 255));
    Gdiplus::Font f(&aile, (float)pyazi(P, 16), Gdiplus::FontStyleRegular, Gdiplus::UnitPixel);
    g.SetClip(kutu);
    g.DrawString(sorYazi.c_str(), -1, &f, Gdiplus::RectF(kutu.X, kutu.Y - sorKay, kutu.Width, sorTam + 40), nullptr, &beyaz);
    g.ResetClip();
  }
  if (sorOkundu) return;
  Gdiplus::Font f(&aile, (float)pyazi(P, 13), Gdiplus::FontStyleRegular, Gdiplus::UnitPixel);
  Gdiplus::SolidBrush soluk(Gdiplus::Color(200, 255, 255, 255));
  Gdiplus::StringFormat saga;
  saga.SetAlignment(Gdiplus::StringAlignmentFar);
  g.DrawString(D(L"devamı var  \u00B7  tekerlekle ya da ok tuşlarıyla kaydır"), -1, &f, Gdiplus::RectF(F(56), F(sorYuk + 170), F(608), F(24)), &saga, &soluk);
}
static void sorBak() { // has the end been on the screen?
  if (sorOkundu || !sorSonda()) return;
  sorOkundu = true;
  if (sorEvet && GetFocus() == sorEvet) SetFocus(GetDlgItem(sorPencere, KS_HAYIR)); // it is switched off for a second, and keys that go to a dead button go nowhere
  if (sorEvet && !sorEvetYazi) ShowWindow(sorEvet, SW_HIDE); // it was there to read on
  else if (sorEvet) {
    SetWindowTextW(sorEvet, sorEvetYazi);
    durDugme(sorPencere, sorEvet); // the press that brought the end up is not the yes
  }
}
static LRESULT CALLBACK sorIslem(HWND h, UINT m, WPARAM w, LPARAM l) {
  LRESULT s;
  if (panelOrtak(sorPan, h, m, w, l, s)) return s;
  switch (m) {
  case DM_GETDEFID: return MAKELONG(KS_HAYIR, DC_HASDEFID);
  case WM_COMMAND:
    if (LOWORD(w) == KS_EVET) {
      if (!sorEvet || !IsWindowEnabled(sorEvet)) return 0;
      if (!sorOkundu) {
        sorKaydir(std::max(1, (int)(sorKutu() / (pyazi(sorPan, 16) * 1.33f)) - 1));
        return 0;
      }
      if (!sorEvetYazi) return 0;
      sorCevap = true;
      soruBitir(h, sorKapali);
    } else if (LOWORD(w) == KS_HAYIR || LOWORD(w) == IDCANCEL) soruBitir(h, sorKapali);
    return 0;
  case WM_TIMER:
    if (w == DUR_SAAT) {
      KillTimer(h, DUR_SAAT);
      EnableWindow(sorEvet, TRUE);
      InvalidateRect(sorEvet, nullptr, FALSE);
    }
    return 0;
  case WM_MOUSEWHEEL:
    sorTeker -= 3 * GET_WHEEL_DELTA_WPARAM(w); // a touchpad sends many small steps
    sorKaydir(sorTeker / 120);
    sorTeker %= 120;
    return 0;
  case WM_CLOSE: soruBitir(h, sorKapali); return 0;
  case WM_DESTROY:
    sorPencere = sorEvet = nullptr;
    panelKapat(sorPan);
    return 0;
  }
  return DefWindowProcW(h, m, w, l);
}
static bool sorTus(const MSG& m) { // the keys that move the text
  if (m.message != WM_KEYDOWN || !sorPencere || GetAncestor(m.hwnd, GA_ROOT) != sorPencere || sorTam <= sorKutu()) return false;
  const int sayfa = std::max(1, (int)(sorKutu() / (pyazi(sorPan, 16) * 1.33f)) - 1);
  const int n = m.wParam == VK_UP ? -1 : m.wParam == VK_DOWN ? 1 : m.wParam == VK_PRIOR ? -sayfa : m.wParam == VK_NEXT ? sayfa : 0;
  if (n) sorKaydir(n);
  return n != 0;
}
static bool sorPenceresi(const std::wstring& yazi, const wchar_t* baslik, const wchar_t* evet) {
  sorCevap = false;
  sorOkundu = true;
  sorBaslik = baslik;
  sorEvetYazi = evet;
  sorYazi = yazi;
  sorKay = 0;
  sorTeker = 0;
  POINT f;
  GetCursorPos(&f);
  MONITORINFO mi{};
  mi.cbSize = sizeof mi;
  GetMonitorInfoW(MonitorFromPoint(f, MONITOR_DEFAULTTOPRIMARY), &mi);
  float d = 0;
  for (float s = panelOlcek(mi, 720, 700), i = 0; i < 4; i++) { // as in durumAc: the height of the text and the scale of the window depend on each other
    sorYuk = std::clamp(ceilf(yaziBoyu(yazi, L"Segoe UI", (float)std::max(lroundf(16 * s), (long)MulDiv(12, (int)GetDpiForSystem(), 96)), (float)lroundf(568 * s)) / s) + 6, 60.f, 460.f);
    d = 146 + sorYuk + 20 + 32;
    s = panelOlcek(mi, 720, d + 102);
  }
  if (!panelAc(sorPan, L"JJSoru", korunan<sorIslem>, L"JJ", 720, d + 102, ozPencere ? ozRenk : 0, sorCizim)) return false;
  sorTam = yaziBoyu(yazi, L"Segoe UI", (float)pyazi(sorPan, 16), (float)pw(sorPan, 568));
  sorPencere = sorPan.p;
  sorOkundu = sorSonda();
  HWND v = panelDugme(sorPan, evet ? D(L"Vazgeç") : D(L"Tamam"), KS_HAYIR, 1, 56, d, 170, 52);
  if (evet || !sorOkundu) sorEvet = panelDugme(sorPan, sorOkundu ? evet : D(L"Devamını oku"), KS_EVET, 0, 244, d, 220, 52);
  if (evet) durDugme(sorPencere, sorEvet);
  panelCiz(sorPan);
  panelGoster(sorPan);
  if (!denemeKay) SetFocus(v);
  return true;
}
static Yanit sorSor(HWND sahip, const std::wstring& yazi, const wchar_t* baslik, const wchar_t* evet) {
  if (sorPencere && !evet) {
    sorSonra = yazi;
    return Yanit::hayir;
  }
  if (sorAcik()) { // one question at a time: the one that stands there comes forward, and this one was not asked, which is not a no
    if (!denemeKay) SetForegroundWindow(sorPencere);
    return Yanit::sorulmadi;
  }
  if (sorPencere) DestroyWindow(sorPencere); // only a word that was read or not: the question comes first
  const bool kapat = sahip && IsWindowEnabled(sahip);
  if (kapat) EnableWindow(sahip, FALSE);
  sorKapali = kapat ? sahip : nullptr;
  if (sorPenceresi(yazi, baslik, evet)) {
    MSG m;
    while (sorPencere) {
      if (GetMessageW(&m, nullptr, 0, 0) <= 0) {
        if (sorPencere) DestroyWindow(sorPencere);
        sorCevap = false;
        sorSonra.clear();
        PostQuitMessage(0);
        break;
      }
      if (m.message == WM_KEYDOWN && m.wParam == 'C' && GetKeyState(VK_CONTROL) < 0 && GetAncestor(m.hwnd, GA_ROOT) == sorPencere) panoyaKoy(sorPencere, satirlar(sorYazi)); // a refusal names a command
      else if (!sorTus(m) && !pencereIletisi(sorPencere, m)) {
        TranslateMessage(&m);
        DispatchMessageW(&m);
      }
    }
  }
  if (kapat && IsWindow(sahip)) {
    EnableWindow(sahip, TRUE);
    if (!denemeKay) SetForegroundWindow(sahip);
  }
  const bool cevap = sorCevap;
  if (!sorSonra.empty()) {
    const std::wstring y = std::exchange(sorSonra, L"");
    sorSor(nullptr, y, D(L"Bilgi"), nullptr);
  }
  return cevap ? Yanit::evet : Yanit::hayir;
}
// May the node of this folder be started? If this program did not make it and nobody was asked yet: the summary and the question now
static Yanit klasorIzni(const std::wstring& y, bool* acilmaz) {
#ifdef JJ_DENETIM
  denemeIzin++;
#endif
  KlasorOzet o;
  const std::wstring& ozet = o.yazi;
  bool var = false;
  arkada([&] {
    var = !klasorKimin(y).empty();
    if (!var) o = klasorOzeti(y, bilinenAglar(), false);
  });
  if (var) return Yanit::evet;
  if (ozet.empty()) {
    bilgi(D(L"Bu klasör okunamadı ya da içinde bir JJ düğümü yok. Hiçbir şey değişmedi."));
    return Yanit::hayir;
  }
  if (o.ozet.empty()) { // nothing to say yes to
    if (acilmaz) *acilmaz = true;
    if (denetim) gunluk("klasor acilmaz: %s", dar(ozet).c_str());
    bilgi(ozet);
    return Yanit::hayir;
  }
  if (denetim) gunluk("klasor soruldu: %s", dar(ozet).c_str());
  const Yanit evet = denetim ? (denemeEvet == 1 ? Yanit::evet : Yanit::hayir) : sorSor(ana, ozet, D(L"Bu düğüm açılsın mı?"), D(L"Düğümü aç"));
  if (evet != Yanit::evet) return evet;
  bool yazildi = false;
  arkada([&] { yazildi = klasorSoruldu(y, o.ozet, o.butun); });
  if (!yazildi) bilgi(D(L"Cevabın yazılamadı ya da klasör bu arada değişti. Hiçbir şey yapılmadı; yeniden dene."));
  return yazildi ? Yanit::evet : Yanit::hayir;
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
    if (sorSor(h, ozet, D(L"Listeye eklensin mi?"), D(L"Listeye ekle")) != Yanit::evet) return;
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
    const float temel = std::clamp(std::min((mi.rcMonitor.right - mi.rcMonitor.left) / 1920.f, (mi.rcMonitor.bottom - mi.rcMonitor.top) / 1080.f), 0.5f, 2.4f),
                enCok = (mi.rcWork.bottom - mi.rcWork.top - 16) / temel - 160; // of the notes that do not fit the screen only the number is written
    // The texts are measured with the letters they are drawn with. How large those are depends on the height of the window, and that on the texts: measured again until both agree
    float s = panelOlcek(mi, 720, 400);
    std::vector<float> yer; // two scales can take turns, each asking for the other because a line breaks elsewhere: from the third round on no text gives a place back, so it ends
    for (int tur = 0; tur < 30; tur++) {
      size_t kacinci = 0;
      auto F = [&](float v) { return (float)lroundf(v * s); };
      auto boy = [&](const std::wstring& t, const wchar_t* yazi, float harf, float gen) {
        const float b = ceilf(yaziBoyu(t, yazi, F(harf), F(gen)) / s) + 1;
        if (kacinci == yer.size()) yer.push_back(b);
        float& onceki = yer[kacinci++];
        return onceki = tur > 2 ? std::max(onceki, b) : b;
      };
      durumYer.clear();
      durumKalan = 0;
      komut = false;
      durumUstYuk = boy(durumUst, L"Segoe UI", 15, 608);
      y = 190 + durumUstYuk - boy(L"X", L"Segoe UI", 15, 608);
      for (size_t i = 0; i < durumNot.size(); i++) {
        const AgNot& n = durumNot[i];
        DurumYer d{};
        d.kisa = y;
        d.kisaYuk = boy(n.kisa, L"Segoe UI", 18, 584);
        d.uzun = y + d.kisaYuk + 3;
        d.uzunYuk = boy(n.uzun, L"Segoe UI", 15, 583);
        float alt = d.uzun + d.uzunYuk;
        if (!n.komut.empty()) {
          d.komut = alt + 10;
          d.komutYuk = boy(n.komut, L"Consolas", 14, 560);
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
      const float yeni = panelOlcek(mi, 720, y + 114);
      if (yeni == s) break;
      s = yeni;
    }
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
