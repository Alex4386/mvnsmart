@echo off
rem Builds the wasm core and runs both benchmarks (native and wasm). Run from anywhere.
pushd "%~dp0..\.."
"%USERPROFILE%\.cargo\bin\cargo.exe" build --release --target wasm32-unknown-unknown -p wince-core || goto :fail
node core\bench\wasm-bench.mjs || goto :fail
"%USERPROFILE%\.cargo\bin\cargo.exe" test --release -p wince-core --test bench -- --ignored --nocapture || goto :fail
popd
exit /b 0
:fail
popd
exit /b 1
