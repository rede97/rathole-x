@echo off
setlocal DisableDelayedExpansion
if not exist "%~dp0rathole-x.exe" (
    echo Extract the entire ZIP before starting the guide.
    pause
    exit /b 1
)
"%~dp0rathole-x.exe" guide
set "result=%errorlevel%"
echo(
pause
exit /b %result%
