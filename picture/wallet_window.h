// ---- the wallet window (amber). The password is shown as dots; the number of characters typed and whether both passwords are equal is said at once.
static Panel kasaPan;
static std::wstring kasaSonuc;
static HWND kSec = nullptr, kVazgec = nullptr, kS[3] = {nullptr, nullptr, nullptr};
// steps: 0 a new one, or are there 24 words · 1 the new 24 words · 2 three words are asked back · 3 password, then the wallet is made · 4 words from a file · 5 done.
// A new wallet does not exist until the end of step 3: if the window is closed nothing was made. The words are only in memory and in the window's image, and are wiped from both when the step is over.
static int kasaAdimi = 0, sinaNo[3] = {0, 0, 0};
static std::string kasaKelime;
static KasaYeri kasaHedef; // settled when the window opens
static std::string kelimeAl(int n) {
  size_t i = 0;
  while (n-- > 0) {
    i = kasaKelime.find(' ', i);
    if (i == std::string::npos) return "";
    i++;
  }
  return kasaKelime.substr(i, kasaKelime.find(' ', i) - i);
}
static void kelimeSil() {
  sil(kasaKelime);
}
static void kasaCizim(Panel& P, Gdiplus::Graphics& g) {
  Gdiplus::FontFamily aile(L"Segoe UI");
  Gdiplus::SolidBrush soluk(Gdiplus::Color(168, 255, 255, 255)), acik(Gdiplus::Color(236, 255, 255, 255));
  Gdiplus::StringFormat sf;
  Gdiplus::Font fMetin(&aile, (float)pyazi(P, 17), Gdiplus::FontStyleRegular, Gdiplus::UnitPixel),
      fDurum(&aile, (float)pyazi(P, 15), Gdiplus::FontStyleRegular, Gdiplus::UnitPixel);
  auto F = [&](float v) { return (float)pw(P, v); };
  const wchar_t* const basliklar[] = {D(L"Cüzdan kur"),   D(L"24 kelimen"),       D(L"Yazdığını sına"),
                                      D(L"Parolanı seç"), D(L"24 kelimeden kur"), D(L"Cüzdanın kuruldu")};
  const std::wstring ag = kasaHedef.ag.empty() ? D(L"JJ ağı") : genis(kasaHedef.ag) + D(L" ağı");
  auto yaz = [&](const std::wstring& t, float y, float yk) {
    g.DrawString(t.c_str(), -1, &fMetin, Gdiplus::RectF(F(56), F(y), F(608), F(yk)), &sf, &acik);
  };
  panelBaslik(P, g, D(L"KEHRİBAR  \u00B7  CÜZDAN"), basliklar[kasaAdimi]);
  switch (kasaAdimi) {
  case 0:
    yaz(agYazi(kasaHedef) + D(L" Bu cüzdan yalnız bu ağ için kurulur; başka bir ağda kullanılmaz."),
        152, 80);
    yaz(D(L"Yeni cüzdanda sana 24 kelime gösterilir. Bu kelimeler cüzdanın kendisidir: bilgisayarın bozulursa cüzdanını onlarla geri alırsın. Yanına kâğıt ve kalem al."),
        250, 100);
    yaz(D(L"Daha önce kurduğun bir cüzdan varsa onu 24 kelimesinden geri alabilirsin."), 370, 60);
    break;
  case 1: {
    yaz(D(L"Sırasıyla kâğıda yaz. Bu kelimeleri bilen herkes JJ'lerini alabilir; kaybedersen kimse geri getiremez. Fotoğrafını çekme, bilgisayara yazma."),
        144, 76);
    Gdiplus::Font fK(&aile, (float)pyazi(P, 19), Gdiplus::FontStyleRegular, Gdiplus::UnitPixel);
    Gdiplus::StringFormat saga;
    saga.SetAlignment(Gdiplus::StringAlignmentFar);
    for (int i = 0; i < 24; i++) {
      const float x = 56 + 208.f * (i / 8), y = 236 + 38.f * (i % 8);
      std::string dk = kelimeAl(i);
      Silen dkSil(dk);
      wchar_t k[16] = L""; // the longest word has eight letters
      SilenDizi kSil(k);
      for (size_t n = 0; n < dk.size() && n < 15; n++) k[n] = (wchar_t)(unsigned char)dk[n];
      g.DrawString((std::to_wstring(i + 1) + L".").c_str(), -1, &fK, Gdiplus::RectF(F(x - 8), F(y), F(42), F(34)), &saga, &soluk);
      g.DrawString(k, -1, &fK, Gdiplus::PointF(F(x + 38), F(y)), &acik);
    }
    break;
  }
  case 2:
    yaz(D(L"Kâğıdına bak ve bu üç kelimeyi yaz."), 152, 40);
    for (int i = 0; i < 3; i++) {
      panelEtiket(P, g, yerlestir(D(L"{1}. KELİME"), {std::to_wstring(sinaNo[i] + 1)}), 212 + 88.f * i);
      panelAltCizgi(P, g, 56, 664, 270 + 88.f * i);
    }
    break;
  case 3: yaz(D(L"Parola cüzdanını yalnız bu bilgisayarda kilitler. Unutursan cüzdanını 24 kelimenle yeniden kurarsın."), 152, 76); break;
  case 4:
    yaz(D(L"24 kelimen ekrana yazılmaz; seçtiğin dosyadan okunur ve yeni parolanla kilitlenir. Cüzdan ") + ag + D(L" için kurulur."), 144, 60);
    panelEtiket(P, g, D(L"24 KELİMENİN YAZILI OLDUĞU DOSYA"), 212);
    panelAltCizgi(P, g, 56, 526, 270);
    break;
  default:
    yaz(kasaSonuc, 152, 330);
    g.DrawString(D(L"Parolanı ve 24 kelimeni ayrı yerlerde sakla."), -1, &fDurum, Gdiplus::RectF(F(56), F(520), F(608), F(40)), &sf, &soluk);
    return;
  }
  if (kasaAdimi == 3 || kasaAdimi == 4) {
    panelEtiket(P, g, D(L"YENİ PAROLA (EN AZ 8 KARAKTER)"), 300);
    panelAltCizgi(P, g, 56, 664, 358);
    panelEtiket(P, g, D(L"PAROLAYI BİR DAHA YAZ"), 388);
    panelAltCizgi(P, g, 56, 664, 446);
  }
  g.DrawString(P.durum.c_str(), -1, &fDurum, Gdiplus::RectF(F(56), F(kasaAdimi == 1 ? 546.f : 514.f), F(608), F(52)), &sf, &acik);
}
static void kasaDurum() {
  if (!kasaPencere || (kasaAdimi != 2 && kasaAdimi != 3 && kasaAdimi != 4)) return;
  bool hazir = false;
  std::wstring m;
  if (kasaAdimi == 2) hazir = GetWindowTextLengthW(kS[0]) && GetWindowTextLengthW(kS[1]) && GetWindowTextLengthW(kS[2]);
  else {
    wchar_t a[300] = L"", b[300] = L"";
    SilenDizi aSil(a), bSil(b);
    GetWindowTextW(kP1, a, 300);
    GetWindowTextW(kP2, b, 300);
    int n = lstrlenW(a);
    if (!n) m = D(L"Yeni parolanı üstteki alana yaz. En az 8 karakter.");
    else if (n < 8) m = std::to_wstring(n) + D(L" karakter yazdın; en az 8 olmalı.");
    else if (!lstrlenW(b)) m = std::to_wstring(n) + D(L" karakter. Şimdi aynısını alttaki alana bir daha yaz.");
    else if (wcscmp(a, b))
      m = D(L"İki alandaki parola aynı değil (") + std::to_wstring(n) + D(L" ve ") + std::to_wstring(lstrlenW(b)) + D(L" karakter).");
    else {
      m = std::to_wstring(n) + D(L" karakter, iki parola aynı. Hazır.");
      hazir = true;
    }
    if (wcschr(a, L' ')) m += D(L" Parolada boşluk var.");
    if (kasaAdimi == 4 && !GetWindowTextLengthW(kDosya)) {
      m = D(L"24 kelimenin yazılı olduğu dosyayı seç ya da bu pencerenin üstüne sürükleyip bırak.");
      hazir = false;
    }
  }
  kasaPan.durum = m;
  if ((IsWindowEnabled(kKur) != 0) != hazir) {
    EnableWindow(kKur, hazir);
    InvalidateRect(kKur, nullptr, FALSE);
  }
  panelCiz(kasaPan);
}
// the fields and buttons of each step
static void kasaAdim(int n) {
  kasaAdimi = n;
  Panel& P = kasaPan;
  P.durum.clear();
  if (n != 1 && n != 2 && n != 3) kelimeSil();
  // the words do not get into screenshots or a shared screen: WDA_EXCLUDEFROMCAPTURE, or in an older Windows WDA_MONITOR. Taken back only after they are painted over (below)
  const bool gizli = n != 1 || denemeKay || SetWindowDisplayAffinity(kasaPencere, 0x11) || SetWindowDisplayAffinity(kasaPencere, 0x1);
  auto gor = [](HWND h, bool v) { ShowWindow(h, v ? SW_SHOWNA : SW_HIDE); };
  gor(kDosya, n == 4);
  gor(kP1, n == 3 || n == 4);
  gor(kP2, n == 3 || n == 4);
  gor(kGoster, n == 3 || n == 4);
  for (HWND h : kS) {
    SetWindowTextW(h, L"");
    gor(h, n == 2);
  }
  gor(kSec, n == 0 || n == 4);
  gor(kVazgec, n != 5);
  if (n == 0) MoveWindow(kSec, pw(P, 306), pw(P, 584), pw(P, 206), pw(P, 52), FALSE);
  else MoveWindow(kSec, pw(P, 544), pw(P, 228), pw(P, 120), pw(P, 40), FALSE);
  MoveWindow(kVazgec, pw(P, n == 0 ? 532.f : 306.f), pw(P, 584), pw(P, n == 2 ? 200.f : 132.f), pw(P, 52), FALSE);
  const wchar_t* const ana[] = {D(L"Yeni cüzdan"), D(L"Yazdım"), D(L"Devam"), D(L"Cüzdanı kur"), D(L"Cüzdanı kur"), D(L"Tamam")};
  SetWindowTextW(kKur, ana[n]);
  SetWindowTextW(kSec, n == 0 ? D(L"24 kelimem var") : D(L"Dosya seç"));
  SetWindowTextW(kVazgec, n == 2 ? D(L"Kelimelere dön") : D(L"Vazgeç"));
  EnableWindow(kKur, n < 2 || n == 5);
  if (n == 1)
    P.durum = gizli ? D(L"Yazdıktan sonra üçü sorulacak. Vazgeçersen hiçbir şey kurulmaz.")
                    : D(L"DİKKAT: Windows bu pencereyi ekran görüntüsünden gizleyemedi. Ekranını paylaşıyorsan önce onu kapat.");
  panelCiz(P);
  kasaDurum();
  InvalidateRect(kasaPencere, nullptr, FALSE);
  for (HWND h : {kKur, kSec, kVazgec, kGoster}) InvalidateRect(h, nullptr, FALSE);
  if (n != 1 && !denemeKay) {
    RedrawWindow(kasaPencere, nullptr, nullptr, RDW_INVALIDATE | RDW_UPDATENOW | RDW_ALLCHILDREN);
    SetWindowDisplayAffinity(kasaPencere, 0);
  }
  if (!denemeKay) SetFocus(n == 2 ? kS[0] : n == 3 ? kP1 : n == 4 ? (GetWindowTextLengthW(kDosya) ? kP1 : kSec) : kKur);
}
static void sinaSor() {
  std::random_device r;
  do
    for (int& x : sinaNo) x = (int)(r() % 24);
  while (sinaNo[0] == sinaNo[1] || sinaNo[1] == sinaNo[2] || sinaNo[0] == sinaNo[2]);
  std::sort(sinaNo, sinaNo + 3);
  kasaAdim(2);
}
static void sinaBak() {
  for (int i = 0; i < 3; i++) {
    std::string y = alanOku(kS[i]), dogru = kelimeAl(sinaNo[i]);
    Silen ySil(y), dSil(dogru);
    y.erase(std::remove_if(y.begin(), y.end(), [](unsigned char c) { return isspace(c) != 0; }), y.end());
    for (char& c : y) c = (char)tolower((unsigned char)c);
    if (y != dogru) {
      kasaPan.durum =
          yerlestir(D(L"{1}. kelime tutmuyor. Kâğıdına bir daha bak; yanlış yazdıysan kelimelere dönüp düzelt."), {std::to_wstring(sinaNo[i] + 1)});
      panelCiz(kasaPan);
      if (!denemeKay) SetFocus(kS[i]);
      return;
    }
  }
  kasaAdim(3);
}
static void kasaBittiGoster(const std::wstring& sonuc) { // the result stands in the window, the only button is "Tamam"
  kasaSonuc = sonuc;
  SetWindowTextW(kP1, L"");
  SetWindowTextW(kP2, L"");
  kasaAdim(5);
  if (ozPencere && odaHazir && ozRenk == 0) {
    odaYerlesim();
    if (!kazmaAcik) {
      const int no = odaNo;
      odaListeGetir("balance");
      if (no != odaNo) return;
      odaDurum(L"");
    }
    odaYenile();
  } // the wallet room behind it shows the new wallet
}
static void kasaKurBas() {
  wchar_t a[300] = L"", yol[MAX_PATH] = L"";
  SilenDizi aSil(a);
  GetWindowTextW(kP1, a, 300);
  GetWindowTextW(kDosya, yol, MAX_PATH);
  const bool yeni = kasaAdimi == 3;
  kasaPan.durum = D(L"Cüzdan kuruluyor, birkaç saniye sürer…");
  EnableWindow(kKur, FALSE);
  panelCiz(kasaPan);
  UpdateWindow(kKur);
  HCURSOR imlec = SetCursor(LoadCursorW(nullptr, IDC_WAIT));
  DWORD kod = 0;
  const HWND bu = kasaPencere;
  std::string parola = dar(a);
  Silen parolaSil(parola);
  const std::string sonuc = yeni ? kasaYeni(kasaKelime, parola, kasaHedef, kod) : kasaGeriYukle(yol, parola, kasaHedef, kod);
  SetCursor(imlec);
  if (kasaPencere != bu) return; // closed, or opened again meanwhile
  kayit("cuzdan: kurulum (%s), ag %s: %s", yeni ? D("yeni") : D("24 kelimeden"), kasaHedef.ag.empty() ? D("asil zincir") : agAdiGecerli(kasaHedef.ag) ? kasaHedef.ag.c_str() : "?",
        kod ? D("olmadi") : D("oldu"));
  if (kod == 0) {
    kasaBittiGoster(genisMetin(sonuc));
    return;
  }
  std::wstring neden = genis(sonuc);
  for (wchar_t& c : neden)
    if (c == L'\r' || c == L'\n') c = L' ';
  if (kasaAyrildi()) // the user left the computer while it worked: emptied here, so that the reason stays
    for (HWND a : {kP1, kP2}) SetWindowTextW(a, L"");
  kasaDurum();
  kasaPan.durum = D(L"Cüzdan kurulamadı. ") + gorunen(neden);
  panelCiz(kasaPan);
}
static void kasaNokta(bool nokta) { // the new password as dots, or as it was typed ("Yazdığımı göster")
  SetWindowLongPtrW(kGoster, GWLP_USERDATA, nokta ? 2 : 3);
  for (HWND a : {kP1, kP2}) {
    SendMessageW(a, EM_SETPASSWORDCHAR, nokta ? 0x25CF : 0, 0);
    InvalidateRect(a, nullptr, TRUE);
  }
  InvalidateRect(kGoster, nullptr, FALSE);
}
static LRESULT CALLBACK kasaIslem(HWND h, UINT m, WPARAM w, LPARAM l) {
  LRESULT s;
  if (panelOrtak(kasaPan, h, m, w, l, s)) return s;
  switch (m) {
  case DM_GETDEFID: return MAKELONG(K_KUR, DC_HASDEFID);
  case WM_COMMAND: {
    int kim = LOWORD(w), ne = HIWORD(w);
    if ((kim == K_P1 || kim == K_P2 || (kim >= K_SINA && kim < K_SINA + 3)) && ne == EN_CHANGE) {
      parolaBos();
      if (kasaPencere && kVazgec) kasaDurum();
    } else if (kim == K_GOSTER && ne == BN_CLICKED) {
      kasaNokta(GetWindowLongPtrW(kGoster, GWLP_USERDATA) == 3);
    } else if (kim == K_SEC && kasaAdimi == 0) kasaAdim(4);
    else if (kim == K_SEC) {
      wchar_t yol[MAX_PATH] = L"";
      OPENFILENAMEW o{};
      o.lStructSize = sizeof o;
      o.hwndOwner = h;
      o.lpstrFile = yol;
      o.nMaxFile = MAX_PATH;
      o.lpstrFilter = ingilizce ? L"Text file\0*.txt\0All files\0*.*\0" : L"Metin dosyası\0*.txt\0Her dosya\0*.*\0";
      o.lpstrTitle = D(L"24 kelimenin yazılı olduğu dosya");
      o.Flags = OFN_FILEMUSTEXIST | OFN_HIDEREADONLY;
      if (GetOpenFileNameW(&o)) {
        SetWindowTextW(kDosya, yol);
        SendMessageW(kDosya, EM_SETSEL, 32000, 32000);
        SendMessageW(kDosya, EM_SCROLLCARET, 0, 0);
        kasaDurum();
      }
    } else if (kim == K_VAZGEC && kasaAdimi == 2) kasaAdim(1);
    else if (kim == K_VAZGEC || kim == IDCANCEL) DestroyWindow(h);
    else if ((kim == K_KUR || kim == IDOK) && IsWindowEnabled(kKur)) switch (kasaAdimi) {
      case 0: {
        EnableWindow(kKur, FALSE);
        std::string k = yeniKelimeler(kasaHedef);
        Silen kSil(k);
        if (kasaPencere != h) break;
        EnableWindow(kKur, TRUE);
        if (k.empty()) {
          kasaPan.durum = D(L"Yeni kelimeler alınamadı: bu resmin yanındaki jjnet.exe eski ya da çalışmıyor.");
          panelCiz(kasaPan);
          break;
        }
        kelimeSil();
        kasaKelime = k;
        kasaAdim(1);
        break;
      }
      case 1: sinaSor(); break;
      case 2: sinaBak(); break;
      case 3:
      case 4: kasaKurBas(); break;
      default: DestroyWindow(h);
      }
    return 0;
  }
  case WM_DROPFILES: { // a file was dropped on the window: the same as "Dosya seç" (the file dialog of Windows does not open)
    HDROP d = (HDROP)w;
    wchar_t yol[MAX_PATH] = L"";
    UINT n = DragQueryFileW(d, 0, yol, MAX_PATH);
    DragFinish(d);
    if (!n || (kasaAdimi != 0 && kasaAdimi != 4)) return 0;
    if (kasaAdimi == 0) kasaAdim(4);
    DWORD oz = GetFileAttributesW(yol);
    if (oz == INVALID_FILE_ATTRIBUTES || (oz & FILE_ATTRIBUTE_DIRECTORY)) {
      kasaDurum();
      kasaPan.durum = D(L"Bu bir klasör. 24 kelimenin yazılı olduğu dosyanın kendisini bırak.");
      panelCiz(kasaPan);
      return 0;
    }
    SetWindowTextW(kDosya, yol);
    SendMessageW(kDosya, EM_SETSEL, 32000, 32000);
    SendMessageW(kDosya, EM_SCROLLCARET, 0, 0);
    kasaDurum();
    if (!denemeKay) {
      SetForegroundWindow(h);
      SetFocus(kP1);
    }
    return 0;
  }
  case WM_CLOSE: DestroyWindow(h); return 0;
  case WM_DESTROY:
    kelimeSil();
    for (HWND a : {kP1, kP2, kS[0], kS[1], kS[2]})
      if (a) SetWindowTextW(a, L"");
    kasaPencere = nullptr;
    kVazgec = nullptr;
    panelKapat(kasaPan);
    return 0;
  }
  return DefWindowProcW(h, m, w, l);
}
static void kasaPenceresiAc() {
  if (kasaPencere) {
    SetForegroundWindow(kasaPencere);
    return;
  }
  const KasaYeri yer = simdikiKasa();
  if (!kasasiYok(yer)) return;
  kasaHedef = yer;
  kasaHedef.hesap = 0;
  kasaSonuc.clear();
  kasaAdimi = 0;
  kVazgec = nullptr; // the network of the wallet: settled when the window opens, does not change after that
  if (!panelAc(kasaPan, L"JJKasa", korunan<kasaIslem>, D(L"JJ cüzdanı: cüzdan kur"), 720, 688, 0, kasaCizim)) return;
  kasaPencere = kasaPan.p;
  Panel& P = kasaPan;
  DragAcceptFiles(kasaPencere, TRUE); // a file can be dropped on the window
  kDosya = panelAlan(P, tohumDosyasi, ES_AUTOHSCROLL | ES_READONLY, 0, P.metin, 52, 238, 474, 26);
  for (int i = 0; i < 3; i++) {
    kS[i] = panelAlan(P, L"", WS_TABSTOP | ES_AUTOHSCROLL, K_SINA + i, P.yazi, 50, 234 + 88.f * i, 614, 32);
    SendMessageW(kS[i], EM_LIMITTEXT, 20, 0);
  }
  kP1 = panelAlan(P, L"", WS_TABSTOP | ES_PASSWORD | ES_AUTOHSCROLL, K_P1, P.yazi, 50, 322, 614, 32);
  kP2 = panelAlan(P, L"", WS_TABSTOP | ES_PASSWORD | ES_AUTOHSCROLL, K_P2, P.yazi, 50, 410, 614, 32);
  kGoster = panelDugme(P, D(L"Yazdığımı göster"), K_GOSTER, 2, 56, 466, 230, 30);
  kKur = panelDugme(P, L"", K_KUR, 1, 56, 584, 230, 52);
  kSec = panelDugme(P, L"", K_SEC, 0, 544, 228, 120, 40);
  kVazgec = panelDugme(P, L"", K_VAZGEC, 0, 306, 584, 132, 52);
  SendMessageW(kP1, EM_SETPASSWORDCHAR, 0x25CF, 0);
  SendMessageW(kP2, EM_SETPASSWORDCHAR, 0x25CF, 0);
  SendMessageW(kP1, EM_LIMITTEXT, 200, 0);
  SendMessageW(kP2, EM_LIMITTEXT, 200, 0);
  panelGoster(P);
  kasaAdim(tohumDosyasi.empty() ? 0 : 4);
}
