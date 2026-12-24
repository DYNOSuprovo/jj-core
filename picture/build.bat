@echo off
rem The picture as a program of its own: build.bat [out.exe] [check]
rem "check": with the trial options; never for users
cd /d "%~dp0"
call "C:\Program Files (x86)\Microsoft Visual Studio\2022\BuildTools\VC\Auxiliary\Build\vcvars64.bat" >nul
if "%~1"=="" (set OUT=jj.exe) else (set OUT=%~1)
set CHECK=
if "%~2"=="check" set CHECK=/DJJ_DENETIM
rc /nologo /fo "%TEMP%\jj-picture.res" jj.rc || exit /b 1
cl /nologo /std:c++17 /O2 /MT /EHsc /utf-8 /W3 /GS /sdl /guard:cf /D_CRT_SECURE_NO_WARNINGS %CHECK% jj.cpp "%TEMP%\jj-picture.res" /Fo"%TEMP%\jj-picture.obj" /Fe"%OUT%" /link /SUBSYSTEM:WINDOWS /DELAYLOAD:advapi32.dll delayimp.lib /DEPENDENTLOADFLAG:0x800 /guard:cf /DYNAMICBASE /HIGHENTROPYVA /NXCOMPAT user32.lib gdi32.lib gdiplus.lib shlwapi.lib shell32.lib winhttp.lib ole32.lib comdlg32.lib uxtheme.lib advapi32.lib || exit /b 1
del "%TEMP%\jj-picture.obj" "%TEMP%\jj-picture.res" >nul 2>&1
echo done: %OUT%
