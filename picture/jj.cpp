// The living picture of JJ: a native Windows program (Win32, C++17, no further library). Names in the code are Turkish without accents; README.md has a word list.
// No frame, title, corner or background: only the lines stand on the screen. A line can be grabbed and dragged; a click on an empty place goes to what is below.
// The shape is made here from a fixed seed (9032026), the same as in the desktop wallpaper; no picture file is read for it.
// Only the JJ in the middle turns: its speed is the number of transactions (few: slow, many: fast).
// Four colours, four jobs: amber mining · turquoise messages · green mail · violet sites and names. Each job sparks in its own colour.
// Events: a block is found -> the reward flows along the branches to the tips.  a transaction -> from one tip into the JJ and out to another.
// jj.exe                  on the desktop; listens to the node on port 7801. Without a node the picture stands still and says so; no event is invented
// jj.exe --demo           a show without a node: the events are made up; the menu and the windows say so
// jj.exe --ag 7805        listens to the node on another port (--ag 0: to none)
// jj.exe --kare a.png     draws one frame into a file, without a window (check build)
#define UNICODE
#define _UNICODE
#define NOMINMAX
#include <windows.h>
#include <bcrypt.h>
#include <shellapi.h>
#include <commdlg.h>
#include <shlobj.h>
#include <shlwapi.h>
#include <winhttp.h>
#include <uxtheme.h>
#include <objidl.h>
#include <algorithm>
#include <array>
#include <atomic>
#include <cmath>
#include <cstdint>
#include <cstdio>
#include <cstring>
#include <exception>
#include <functional>
#include <map>
#include <mutex>
#include <set>
#include <string>
#include <thread>
#include <random>
#include <vector>
#include <unordered_map>
#include <string_view>
namespace Gdiplus {
using std::min;
using std::max;
} // namespace Gdiplus
#include <gdiplus.h>
#include <malloc.h>
#include <new>
#pragma comment(lib, "ws2_32.lib")
#pragma comment(lib, "bcrypt.lib")

// Parts of one program, in this order; each uses what the ones above it have.
#include "program.h"
#include "shape.h"
#include "draw.h"
#include "language.h"
#include "waves.h"
#include "live.h"
#include "data.h"
#include "node.h"
#include "window.h"
#include "wallet.h"
#include "jobs.h"
#include "gateway.h"
#include "records.h"
#include "passage.h"
#include "room.h"
#include "news.h"
#include "panels.h"
#include "wallet_window.h"
#include "confirm.h"
#include "network_window.h"
#include "trial.h"
#include "swaps.h"
#include "tray.h"
#include "watch.h"
#ifdef JJ_DENETIM
#include "self_test.h"
#endif

#ifdef JJ_IN_JJNET
// src/picture.rs. klasor, kapi: folder and port of the node to begin with (nullptr: none is known); yeni: the setup has just made it, otherwise the network chosen last stays
extern "C" int jj_picture(const wchar_t* klasor, int kapi, int yeni) {
  const HINSTANCE h = GetModuleHandleW(nullptr);
#else
int WINAPI wWinMain(HINSTANCE h, HINSTANCE, PWSTR, int) {
  if (!SetDefaultDllDirectories(LOAD_LIBRARY_SEARCH_SYSTEM32)) return 4; // from here on libraries come from the folder of Windows only; jjnet does the same (src/services.rs)
#ifdef JJ_DENETIM
  const wchar_t* klasor = nullptr; // jj_picture gets them from jjnet; here only --ilk-klasor and --ilk-kapi set them (build.bat ... check)
  int kapi = 0;
#endif
#endif
  anaIs = GetCurrentThreadId();
  ornek = h;
  SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
  CoInitializeEx(nullptr, COINIT_APARTMENTTHREADED);
  QueryPerformanceFrequency(&saatHizi);
  QueryPerformanceCounter(&saatBas);
  std::wstring gezginYolu, kapiPng, ucretPng, durumPng, notYolu, kareYolu, kendiYolu, pencereYolu, kasaDeneKasa, sonucYolu, ozDenePng, ozKomut, ozA1, ozA2, ozA3,
      ozParolaDene;
  std::wstring kapanPng, takasAdim, klasorPng;
  bool takasTam = false;
  bool acilisDene = false;
  int gecDene = 0, izleSn = 0, renkNo = 0, denemeBekle = 2800, kapiSaniye = 0;
  float sure = 4, olcekIstek = 0;
  int n = 0;
  LPWSTR* a = argumanlar(n);
#ifdef JJ_DENETIM
  for (int i = 1; i + 1 < n; i++)
    if (!wcscmp(a[i], L"--ag-klasor")) agKlasor = a[i + 1];
    else if (!wcscmp(a[i], L"--ilk-klasor")) klasor = a[i + 1]; // as jjnet opens the picture by double-click; the port is that of --ilk-kapi
    else if (!wcscmp(a[i], L"--ilk-kapi")) kapi = _wtoi(a[i + 1]);
  for (int i = 1; i + 1 < n; i++)
    if (!wcscmp(a[i], L"--dil")) dilAyari = wcscmp(a[i + 1], L"en") ? 1 : 2;
#endif
  if (const std::wstring y = ayarYolu(); !y.empty() && !dilAyari) dilAyari = (int)GetPrivateProfileIntW(L"pencere", L"dil", 0, y.c_str());
  dilKur();
#ifdef JJ_IN_JJNET
  const bool ilkDugum = klasor && (yeni || agAyar(L"kapi").empty());
  if (ilkDugum) agKapi = kapi;
  else
#endif
  if (const int k = _wtoi(agAyar(L"kapi").c_str()); k > 0 && k < 65536) agKapi = k; // the network chosen last; --ag goes before it
  for (int i = 1; i < n; i++)
    if (!wcscmp(a[i], L"--demo")) {
      demo = true;
      agKapi = 0;
      for (int k = i; k + 1 < n; k++) a[k] = a[k + 1];
      n--;
      break;
    } // the only option without a value
  for (int i = 1; i + 1 < n; i += 2) {
    std::wstring k = a[i];
    if (k == L"--ag") {
      agKapi = _wtoi(a[i + 1]);
      continue;
    }
    if (k == L"--izle-adres") {
      izleAdres = dar(a[i + 1]);
      continue;
    }
#ifndef JJ_DENETIM
    return 2; // the user's program takes no other option: the trial paths exist only in the check build (build.bat <out> check)
#else
    if (k == L"--izle") izleSn = _wtoi(a[i + 1]);
    else if (k == L"--kare") kareYolu = a[i + 1];
    else if (k == L"--kendini-dene") kendiYolu = a[i + 1];
    else if (k == L"--sure") sure = (float)_wtof(a[i + 1]);
    else if (k == L"--olcek") olcekIstek = (float)_wtof(a[i + 1]);
    else if (k == L"--gezgin") swscanf(a[i + 1], L"%dx%d", &gezW, &gezH);
    else if (k == L"--bak") swscanf(a[i + 1], L"%f,%f", &bakU, &bakV);
    else if (k == L"--onizle") onizleOlcek = (float)_wtof(a[i + 1]);
    else if (k == L"--gezgin-dene") gezginYolu = a[i + 1];
    else if (k == L"--odeme-dene") odemeDene = _wtoi(a[i + 1]);
    else if (k == L"--gunluk") gunlukYolu = a[i + 1];
    else if (k == L"--tohum-dosyasi") tohumDosyasi = a[i + 1];
    else if (k == L"--pencere-dene") pencereYolu = a[i + 1];
    else if (k == L"--kasa-dene") kasaDeneKasa = a[i + 1];
    else if (k == L"--sonuc") sonucYolu = a[i + 1];
    else if (k == L"--ozellik-dene") ozDenePng = a[i + 1];
    else if (k == L"--renk") renkNo = _wtoi(a[i + 1]);
    else if (k == L"--bekle") denemeBekle = _wtoi(a[i + 1]);
    else if (k == L"--sekme") denemeSekme = _wtoi(a[i + 1]);
    else if (k == L"--tikla") denemeTikla = _wtoi(a[i + 1]);
    else if (k == L"--ag-klasor") agKlasor = a[i + 1];
    else if (k == L"--dil") {
    } else if (k == L"--gec-dene") gecDene = _wtoi(a[i + 1]);
    else if (k == L"--kapan-dene") kapanPng = a[i + 1];
    else if (k == L"--takas-dene") takasAdim = a[i + 1];
    else if (k == L"--takas-tam") takasTam = true;
    else if (k == L"--dinlenmez") denemeDinlenmez = _wtoi(a[i + 1]);
    else if (k == L"--takas-ek") takasEk = a[i + 1];
    else if (k == L"--acilis-dene") acilisDene = true;
    else if (k == L"--klasor-dene") klasorDene = a[i + 1];
    else if (k == L"--klasor-resim") klasorPng = a[i + 1]; // with --klasor-dene: the question about it as an image
    else if (k == L"--evet-dene") denemeEvet = _wtoi(a[i + 1]); // the folder is not added; 1: yes, 0: no to the question whether its node may start; 2: started without asking
    else if (k == L"--elle-dene") {
      denetim = true;
      denemeKay = 30000;
    } else if (k == L"--onay-dene") onayTur = a[i + 1];
    else if (k == L"--onay-resim") onayPng = a[i + 1];
    else if (k == L"--uc") denemeUc = _wtoi(a[i + 1]);
    else if (k == L"--liste-dene") denemeListe = a[i + 1];
    else if (k == L"--teker") denemeTeker = _wtoi(a[i + 1]);
    else if (k == L"--satir-ac") denemeSatir = _wtoi(a[i + 1]);
    else if (k == L"--don-dene") denemeDon = a[i + 1];
    else if (k == L"--mesgul") denemeMesgul = _wtoi(a[i + 1]);
    else if (k == L"--arada-yaz") denemeArada = a[i + 1];
    else if (k == L"--oda-degis") denemeOda = _wtoi(a[i + 1]);
    else if (k == L"--ara") denemeAra = _wtoi(a[i + 1]);
    else if (k == L"--odak") odaOdakZorla = _wtoi(a[i + 1]);
    else if (k == L"--cikis-dene") denemeCikis = _wtoi(a[i + 1]);
    else if (k == L"--cevap") denemeCevap = _wtoi(a[i + 1]);
    else if (k == L"--yaz") denemeYaz = a[i + 1];
    else if (k == L"--kasa-yolu") denemeKasa = a[i + 1];
    else if (k == L"--ozellik-komut") ozKomut = a[i + 1];
    else if (k == L"--alan1") ozA1 = a[i + 1];
    else if (k == L"--alan2") ozA2 = a[i + 1];
    else if (k == L"--alan3") ozA3 = a[i + 1];
    else if (k == L"--parola-dene") ozParolaDene = a[i + 1];
    else if (k == L"--ucret-dene") ucretTur = a[i + 1];
    else if (k == L"--ucret-pencere-dene") ucretPng = a[i + 1];
    else if (k == L"--durum-pencere-dene") durumPng = a[i + 1];
    else if (k == L"--notlar-dene") notYolu = a[i + 1];
    else if (k == L"--dugum-kaydi") dugumKaydi = a[i + 1];
    else if (k == L"--ana-bas") denemeBas = _wtoi(a[i + 1]);
    if (k == L"--kapi-anahtar") kapiAnahtarYolu = a[i + 1];
    else if (k == L"--kapi-pencere-dene") kapiPng = a[i + 1];
    else if (k == L"--kapi-pencere-tur") kapiPngTur = a[i + 1];
    else if (k == L"--kapi-dene") kapiSaniye = _wtoi(a[i + 1]);
    else if (k == L"--cuzdan-programi") denemeCuzdan = a[i + 1];
    else if (k == L"--cuzdan-suresi") denemeSure = _wtoi(a[i + 1]);
#endif
  }
#ifndef JJ_DENETIM
  if (n > 1 && n % 2 == 0) return 2; // an option without its value
#endif
  ULONG_PTR gdi;
  Gdiplus::GdiplusStartupInput gi;
  Gdiplus::GdiplusStartup(&gdi, &gi, nullptr);
  logoYukle(h);
  sekilKur();
#ifdef JJ_DENETIM
  if (!kendiYolu.empty()) return kendiniDene(kendiYolu);
  if (!kareYolu.empty()) {
    if (agKapi) {
      surekli("ag", agDongu);
      Sleep(1500);
      WSADATA w;
      WSAStartup(MAKEWORD(2, 2), &w);
      agListeBak();
    }
    ol = olcekIstek > 0 ? olcekIstek : 0.5f;
    return kareModu(kareYolu, sure);
  }
  if (izleSn > 0) {
    ol = olcekIstek > 0 ? olcekIstek : 0.5f;
    return izle(izleSn, sonucYolu);
  }
  if (!gezginYolu.empty()) return gezginDene(gezginYolu, olcekIstek);
  if (!pencereYolu.empty()) return pencereDene(pencereYolu);
  if (!ucretPng.empty()) {
    denemeKay = 30000;
    if (!ucretPenceresi(std::clamp(renkNo, 0, 3), ozA1.empty() ? L"0,05" : ozA1,
                        ozA2.empty() ? L"12,5 JJ gönderilecek\nAlıcı: ornek.jj" : ozA2 + (ozA3.empty() ? L"" : L"\n" + ozA3)))
      return 1;
    panelGoruntu(ucretPencere, ucretPng);
    DestroyWindow(ucretPencere);
    return 0;
  } // check build: image of the question about the fee
  if (!kapanPng.empty()) {
    denemeKay = 30000;
    if (!kapanPenceresi()) return 1;
    panelGoruntu(kapanPencere, kapanPng);
    DestroyWindow(kapanPencere);
    return 0;
  }
  if (!takasAdim.empty() && !takasTam) {
    if (agKapi) {
      surekli("ag", agDongu);
      for (int i = 0; i < 100 && !agVar; i++) Sleep(100);
    }
    if (kareYolu.empty() && !ozA1.empty()) {
      std::lock_guard<std::mutex> kl(agKilit);
      agAgi = dar(ozA1);
      agAgiVar = true;
    }
    return takasDene(takasAdim);
  } // --alan1: sample name of a network when there is no node
  if (acilisDene) {
    const bool a0 = acilisVar();
    acilisYaz(true);
    const bool a1 = acilisVar();
    acilisYaz(false);
    const bool a2 = acilisVar();
    return !a0 && a1 && !a2 ? 0 : 1;
  }
  if (!notYolu.empty() || !durumPng.empty()) { // check build: notes of the node (as text, or an image of the window "Ağın durumu")
    surekli("ag", agDongu);
    if (!izleAdres.empty()) surekli("izleme", izleDongu);
    Sleep((DWORD)std::max(1200, std::min(denemeBekle, 10000)));
    if (!notYolu.empty())
      if (FILE* f = _wfopen(notYolu.c_str(), L"wb")) {
        std::lock_guard<std::mutex> kl(agKilit);
        fprintf(f, "%s|%s\n", agVar ? "acik" : agAciliyor ? "aciliyor" : agAcilamadi ? "acilamadi" : "yok", agSurum.c_str());
        for (const AgNot& x : agNotlar) fprintf(f, "%s|%s|%s\n", dar(x.kisa).c_str(), dar(x.uzun).c_str(), dar(x.komut).c_str());
        fclose(f);
      }
    if (!durumPng.empty()) {
      denemeKay = 30000;
      if (agKapi) {
        WSADATA w;
        WSAStartup(MAKEWORD(2, 2), &w);
        agListeBak();
      }
      durumPenceresiAc();
      if (denemeSekme && durumPencere) SendMessageW(durumPencere, WM_COMMAND, KD_DEVAM, 0);
      if (!durumPencere) return 1;
      panelGoruntu(durumPencere, durumPng);
      DestroyWindow(durumPencere);
    }
    return 0;
  }
  denemeParola = ozParolaDene;
  if (!ozDenePng.empty()) {
    denemeAlan[0] = ozA1;
    denemeAlan[1] = ozA2;
    denemeAlan[2] = ozA3;
    denemeSonuc = sonucYolu;
  }
  if (!klasorDene.empty()) {
    bool oldu = false;
    WSADATA w;
    WSAStartup(MAKEWORD(2, 2), &w);
    agListeBak();
    denetim = true;
    const KlasorOzet o = baglanti(klasorDene) ? KlasorOzet{} : klasorOzeti(klasorDene, bilinenAglar(), true);
    if (!klasorPng.empty()) {
      denemeKay = 30000;
      if (o.yazi.empty() || !sorPenceresi(o.yazi, D(L"Listeye eklensin mi?"), D(L"Listeye ekle"))) return 1;
      panelGoruntu(sorPencere, klasorPng);
      return 0;
    }
    const std::wstring ozet = o.yazi, soz = denemeEvet < 0 ? klasorEkle(klasorDene, o.ozet, oldu) : L"";
    agListeBak();
    FILE* f = _wfopen(sonucYolu.c_str(), L"w");
    if (f) {
      fprintf(f, "%d %s\n", oldu, dar(soz).c_str());
      for (const AgSecenek& x : agListe) fprintf(f, "%d %s [%s] key %d\n", x.kapi, x.ad.c_str(), dar(genis(x.klasor)).c_str(), (int)!kapiAnahtari(x.kapi).empty());
      fprintf(f, "%s\n", dar(ozet).c_str());
      fclose(f);
      if (!denemeCuzdan.empty()) // and started, as when it is chosen in the menu
        for (const AgSecenek& x : std::vector<AgSecenek>(agListe))
          if (x.klasor == Ham(klasorDene) && !x.acik && (denemeEvet < 0 || denemeEvet == 2 || klasorIzni(klasorDene) == Yanit::evet)) dugumBaslat(x, true);
    }
    return 0;
  }
  if (!ozDenePng.empty() && agKapi) {
    WSADATA w;
    WSAStartup(MAKEWORD(2, 2), &w);
    agListeBak();
  }
  if (!ozDenePng.empty()) return ozellikDene(std::clamp(renkNo, 0, 3), ozDenePng, denemeBekle);
  if (!ozKomut.empty()) { // check build: runs the way used by the colour windows (with a throwaway wallet)
    std::vector<std::string> kalan{dar(ozKomut)};
    if (!ozA1.empty()) kalan.push_back(dar(ozA1));
    if (!ozA2.empty()) kalan.push_back(dar(ozA2));
    if (!ozA3.empty()) kalan.push_back(dar(ozA3));
    DWORD kod = 1;
    std::string ek;
    std::wstring neden;
    const KasaYeri yer = simdikiKasa();
    const bool para = paraIsi(kalan[0].c_str());
    const bool olur = !para || onayAl(kalan, ek, neden, ozPencere, ozRenk, yer);
    std::string c = !olur                                      ? dar(neden)
                    : kalan[0] == "#sayfa" && kalan.size() > 2 ? sayfaYayinla(kalan[1], kalan[2], dar(ozParolaDene), kod, yer)
                                                               : cuzdanKomutu(kalan, dar(ozParolaDene), kod, ek, yer);
    FILE* f = _wfopen(sonucYolu.c_str(), L"w");
    if (f) {
      fprintf(f, "cikis %lu\n%s", kod, c.c_str());
      fclose(f);
    }
    return (int)kod;
  }
  if (!kapiPng.empty()) return kapiPencereDene(kapiPng);
  if (kapiSaniye > 0) return kapiDene(kapiSaniye, dar(ozParolaDene));
  if (!kasaDeneKasa.empty()) { // check build: runs the setup used by the window with a throwaway wallet
    DWORD kod;
    KasaYeri yer;
    yer.yol = kasaDeneKasa;
    std::string c = kasaGeriYukle(tohumDosyasi, "pencere-deneme-1", yer, kod);
    FILE* f = _wfopen(sonucYolu.c_str(), L"w");
    if (f) {
      fprintf(f, "cikis %lu\n%s", kod, c.c_str());
      fclose(f);
    }
    return (int)kod;
  }
#endif

#ifdef JJ_DENETIM
  if (!takasTam && !kosucu() && !kendiMasasi()) {
    kayit("deneme yapisi bu ekranda acilmaz");
    return 3;
  }
#endif
  const std::wstring tekAdi = agKlasor.empty() ? L"JJYasayanResim" : L"JJYasayanResimDeneme";
  // one picture at a time; in a check build one of each folder, so that trials that run side by side do not end each other
  std::wstring tekKilit = tekAdi;
  if (!agKlasor.empty()) { // however the folder is written
    wchar_t tam[32768];
    const DWORD n = GetFullPathNameW(agKlasor.c_str(), 32768, tam, nullptr);
    std::wstring y = n && n < 32768 ? std::wstring(tam, n) : agKlasor;
    while (y.size() > 3 && y.back() == L'\\') y.pop_back();
    CharLowerW(y.data());
    tekKilit += std::to_wstring(std::hash<std::wstring>{}(y));
  }
  const std::wstring anaBaslik = agKlasor.empty() ? L"JJ" : tekKilit; // the second start finds the window of its own folder by it
  tekKopya = CreateMutexW(nullptr, TRUE, tekKilit.c_str());
  for (int i = 0; i < 25 && GetLastError() == ERROR_ALREADY_EXISTS; i++) {
    CloseHandle(tekKopya);
    if (const HWND eski = i == 7 ? FindWindowW(tekAdi.c_str(), anaBaslik.c_str()) : nullptr) {
      DWORD kim = 0;
      GetWindowThreadProcessId(eski, &kim);
      AllowSetForegroundWindow(kim);
      PostMessageW(eski, WM_APP + 9, 0, 0);
      return 0;
    }
    Sleep(200);
    tekKopya = CreateMutexW(nullptr, TRUE, tekKilit.c_str());
  }
  if (GetLastError() == ERROR_ALREADY_EXISTS)
    return 0; // does not open twice: the one that is open shows the window of its icon (while changing the network it waits for the old one to close)
  gorusKirp = true;
  ekranOku();
  ayarOku();
#ifdef JJ_IN_JJNET
  if (ilkDugum) { // this picture starts it if it does not run (kendiDugumum), and asks about it when it closes
    if (yerelKlasor(klasor) && klasorKimin(klasor).empty()) {
      ilkKlasor = klasor; // not ours yet: asked first (kendiSor), and written down after a yes
      ilkKapi = kapi;
    } else {
      agAyarYaz(L"kapi", std::to_wstring(kapi));
      agAyarYaz(L"baslattigim", klasor);
    }
  }
#endif
  if (olcekIstek > 0) ol = hedefOl = std::clamp(olcekIstek, OL_EN_AZ, OL_EN_COK);
  if (takasTam) {
    denetim = true;
    denemeKay = 30000;
    gorusEkran = RECT{30000, 0, 31920, 1080};
    merkezX = 30960;
    merkezY = 540;
    ol = hedefOl = 0.5f;
  } // check build: the whole picture outside the screen
  olay = Rastgele(GetTickCount());
  WNDCLASSW s{};
  s.hInstance = h;
  s.lpfnWndProc = korunan<anaIslem>;
  s.lpszClassName = tekAdi.c_str();
  s.hCursor = LoadCursorW(nullptr, IDC_SIZEALL);
  s.hIcon = LoadIconW(h, MAKEINTRESOURCEW(1));
  RegisterClassW(&s);
  // layered window: a transparent pixel lets the click through to what is below, a pixel with a line belongs to the window
  ana = CreateWindowExW(WS_EX_LAYERED | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE, s.lpszClassName, anaBaslik.c_str(), WS_POPUP, 0, 0, 16, 16,
                        nullptr, nullptr, h, nullptr);
  boyutKur();
  sonKare = simdiMs();
  kare();
  ShowWindow(ana, SW_SHOWNOACTIVATE);
  yerineOtur();
  bekciKur(ana);
  tepsiKoy();
  if (ilkAcilis && tepsiVar) {
    ayarYaz(); // first: what cannot be written down would be said at every start
#ifndef JJ_DENETIM
    if (GetFileAttributesW(ayarYolu().c_str()) != INVALID_FILE_ATTRIBUTES) ilkHaber();
#endif
  }
  kayit("basladi: merkez %d,%d · olcek %.3f · kaynak %s", merkezX, merkezY, ol, demo ? D("taklit (--demo)") : D("dugum"));
  surekli("saat", zamanDongu);
  if (agKapi) {
    surekli("ag", agDongu);
    surekli("siteler", kapiDongu);
    surekli("kayitlar", kayitDongu);
    surekli("kutu", kutuDongu);
    surekli("takas", takasDongu);
    surekli("ag listesi", agListeDongu);
    if (!izleAdres.empty()) surekli("izleme", izleDongu);
  }
#ifdef JJ_DENETIM
  if (gecDene)
    std::thread([gecDene] {
      Sleep(6000);
      PostMessageW(ana, WM_APP + 10, gecDene, 0);
    }).detach(); // check build: goes to that port as if chosen in the menu
  if (takasTam) {
    for (int i = 0; i < 100 && !agVar; i++) Sleep(100);
    const int r = takasDene(takasAdim);
    calisiyor = false;
    ExitProcess(r);
  }
#endif
  MSG m;
  while (GetMessageW(&m, nullptr, 0, 0) > 0) {
    if (pencereIletisi(kasaPencere, m) || pencereIletisi(ozPencere, m) || pencereIletisi(kapiPencere, m) || pencereIletisi(durumPencere, m) || pencereIletisi(kapanPencere, m) ||
        pencereIletisi(takasPencere, m) || pencereIletisi(tepsiPencere, m))
      continue;
    TranslateMessage(&m);
    DispatchMessageW(&m);
  }
  cik();
}
