@echo off
rem Builds the wince-ffi static library and compiles/runs smoke.c against it with MSVC.
rem Usage (from anywhere): wince\ffi\examples\c\build.bat
setlocal
set HERE=%~dp0
set WINCE=%HERE%..\..\..
set VCVARS=C:\Program Files\Microsoft Visual Studio\2022\Community\VC\Auxiliary\Build\vcvars64.bat
if not exist "%VCVARS%" (
  echo vcvars64.bat not found: %VCVARS%
  exit /b 1
)
call "%VCVARS%" >nul || exit /b 1
where cargo >nul 2>nul || set "PATH=%PATH%;%USERPROFILE%\.cargo\bin"

cargo build -p wince-ffi --manifest-path "%WINCE%\Cargo.toml" || exit /b 1

set OUT=%WINCE%\target\c-smoke
if not exist "%OUT%" mkdir "%OUT%"
rem /wd4127: the sizeof checks are constant conditions on purpose.
cl /nologo /W4 /WX /wd4127 /utf-8 /std:c11 /MD /I "%WINCE%\ffi\include" "%HERE%smoke.c" /Fo"%OUT%\smoke.obj" /Fe"%OUT%\smoke.exe" ^
  /link "%WINCE%\target\debug\wince_ffi.lib" kernel32.lib ntdll.lib userenv.lib ws2_32.lib dbghelp.lib ^
  synchronization.lib || exit /b 1

"%OUT%\smoke.exe"
exit /b %ERRORLEVEL%
