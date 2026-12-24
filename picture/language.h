// ---- language: the texts stand in the code in Turkish; with English chosen D() gives the one from dil_en.h. A text without one stays Turkish (texts.py lists them). Names that go to files, the node or the wallet program do not pass D.
#include "english.h"
static std::atomic<bool> ingilizce{false};
static int dilAyari = 0; // dilAyari: 0 the language of Windows · 1 Turkish · 2 English
static const wchar_t* D(const wchar_t* k) {
  if (!ingilizce) return k;
  static const std::unordered_map<std::wstring_view, const wchar_t*> m = [] {
    std::unordered_map<std::wstring_view, const wchar_t*> x;
    for (const auto& c : DIL_GENIS) x[c.tr] = c.en;
    return x;
  }();
  auto i = m.find(k);
  return i == m.end() ? k : i->second;
}
static const char* D(const char* k) {
  if (!ingilizce) return k;
  static const std::unordered_map<std::string_view, const char*> m = [] {
    std::unordered_map<std::string_view, const char*> x;
    for (const auto& c : DIL_DAR) x[c.tr] = c.en;
    return x;
  }();
  auto i = m.find(k);
  return i == m.end() ? k : i->second;
}
static std::wstring yerlestir(const wchar_t* kalip, std::initializer_list<std::wstring> v) {
  std::wstring o;
  for (const wchar_t* p = kalip; *p; p++)
    if (*p == L'{' && p[1] > L'0' && p[1] <= L'9' && p[2] == L'}' && (size_t)(p[1] - L'1') < v.size()) {
      o += v.begin()[p[1] - L'1'];
      p += 2;
    } else o += *p;
  return o;
} // {1} {2}: the order of words depends on the language
static char ondalik() { return ingilizce ? '.' : ','; }
template <class S> static S rakam(S s) {
  if (!ingilizce || s.find(',') == S::npos) return s;
  for (auto c : s)
    if (!(c >= '0' && c <= '9') && c != '.' && c != ',' && c != '+' && c != '-' && c != ' ' && c != 'J') return s;
  for (auto& c : s)
    if (c == ',') c = '.';
    else if (c == '.') c = ',';
  return s;
} // 1.234,50 as the wallet shows it is 1,234.50 in English
static std::wstring gorunen(const std::wstring& s) {
  std::wstring o = s;
  if (ingilizce)
    for (size_t i = 0; (i = o.find(L"HATA: ", i)) != std::wstring::npos;) o.replace(i, 6, L"ERROR: ");
  return o;
} // "HATA: " (error) is a mark in the code; on the screen it is written in the chosen language
static void sabitCiz() {
  Hedef H;
  H.w = PW;
  H.h = PH;
  H.ol = ol;
  H.ox = ox;
  H.oy = oy;
  hedefCiz(H);
  sabit.swap(H.px);
}
