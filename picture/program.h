// ---------------------------------------------------------------- this program's own file. With JJ_IN_JJNET the picture is part of jjnet.exe: node and wallet are the same file, and `jjnet picture` is the picture.
// Without it (build.bat) the picture is a program of its own and jjnet.exe stands next to it.
static std::wstring kendiYolu() {
  wchar_t y[MAX_PATH];
  GetModuleFileNameW(nullptr, y, MAX_PATH);
  return y;
}
static std::wstring programKlasoru() {
  const std::wstring k = kendiYolu();
  return k.substr(0, k.find_last_of(L'\\'));
}
// A command line, made from a list of arguments and in no other way. Each stands in it so that the started program reads back exactly this argument (the rule of CommandLineToArgvW:
// a quotation mark gets a backslash, and so does every backslash before a quotation mark). A path that a file names is one argument, whatever is in it
class Komut {
  std::wstring s;

 public:
  std::string is; // the job, for the log: the word after the program
  Komut(const std::vector<std::wstring>& l) {
    if (l.size() > 1)
      for (wchar_t c : l[1].substr(0, 40)) is += c == L'-' || (c < 128 && isalnum(c)) ? (char)c : '?';
    for (const std::wstring& a : l) {
      if (a.find(L'\0') != std::wstring::npos) { // nothing after it would be seen: no command then
        s.clear();
        return;
      }
      if (!s.empty()) s += L' ';
      bool duz = !a.empty();
      for (wchar_t c : a) duz = duz && (c == L'-' || (c < 128 && isalnum(c)));
      if (duz) {
        s += a;
        continue;
      }
      s += L'"';
      size_t ters = 0;
      for (wchar_t c : a) {
        if (c == L'"') s.append(ters + 1, L'\\');
        ters = c == L'\\' ? ters + 1 : 0;
        s += c;
      }
      s.append(ters, L'\\');
      s += L'"';
    }
  }
  const std::wstring& satir() const { return s; }
};
#ifdef JJ_IN_JJNET
static std::vector<std::wstring> resimKomutu() { return {kendiYolu(), L"picture"}; }
static std::wstring jjnetYolu() { return kendiYolu(); }
#else
static std::vector<std::wstring> resimKomutu() { return {kendiYolu()}; }
static std::wstring jjnetYolu() { return programKlasoru() + L"\\jjnet.exe"; }
#endif
// the options of the picture, from [1] on; kept until the program ends
static LPWSTR* argumanlar(int& n) {
  const wchar_t* satir = GetCommandLineW();
#ifdef JJ_DENETIM
  static wchar_t deneme[4096]; // check build: a command line for a start that cannot have one (double-click)
  if (GetEnvironmentVariableW(L"JJ_PICTURE_LINE", deneme, 4096)) satir = deneme;
#endif
  LPWSTR* v = CommandLineToArgvW(satir, &n);
#ifdef JJ_IN_JJNET
  if (n > 1 && !wcscmp(v[1], L"picture")) {
    v++;
    n--;
  }
#endif
  return v;
}
