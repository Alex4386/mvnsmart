@echo off
rem Builds wince_core.lib and compiles + runs smoke.c with MSVC (Visual Studio 2022, x64).
rem Usage: wince\core\examples\c\build-smoke.bat   (from anywhere)
setlocal
set "HERE=%~dp0"
pushd "%HERE%..\..\.."
set "WINCE=%CD%"
popd
where cargo >nul 2>nul || set "PATH=%PATH%;%USERPROFILE%\.cargo\bin"

set "VSWHERE=%ProgramFiles(x86)%\Microsoft Visual Studio\Installer\vswhere.exe"
set "VSDIR="
for /f "usebackq delims=" %%i in (`call "%VSWHERE%" -latest -property installationPath`) do set "VSDIR=%%i"
if not defined VSDIR (echo Visual Studio not found & exit /b 1)
set "PATH=%PATH%;%ProgramFiles(x86)%\Microsoft Visual Studio\Installer"
call "%VSDIR%\VC\Auxiliary\Build\vcvars64.bat" >nul || exit /b 1

pushd "%WINCE%"
cargo build --release -p wince-core || (popd & exit /b 1)
popd

if not exist "%WINCE%\target\smoke" mkdir "%WINCE%\target\smoke"
rem Native libraries reported by: cargo rustc --release -p wince-core --crate-type staticlib -- --print native-static-libs
cl /nologo /std:c11 /W4 /MD /I "%HERE%..\..\include" "%HERE%smoke.c" /Fo"%WINCE%\target\smoke\smoke.obj" /Fe"%WINCE%\target\smoke\smoke.exe" /link "%WINCE%\target\release\wince_core.lib" kernel32.lib ntdll.lib userenv.lib ws2_32.lib dbghelp.lib synchronization.lib || exit /b 1

"%WINCE%\target\smoke\smoke.exe"
