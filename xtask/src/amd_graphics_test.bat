@echo off
rem A test for players who see broken squares in smoke, shields and
rem lightsaber blades on an AMD graphics card. Each test starts kjk with one
rem change to how it draws. kjk uses your normal settings and saves.
rem Your answers go into the file "AMD graphics test results.txt" here.
setlocal
cd /d "%~dp0"
set "RESULTS=AMD graphics test results.txt"
if not exist kjk.exe (
    echo Please extract the whole zip into a folder first, and start this file there.
    pause
    exit /b 1
)

:menu
cls
set "KJK_LEGACY_BLEND="
set "KJK_SOFT_PARTICLES="
echo.
echo   kjk graphics test for AMD cards
echo.
echo   Set Lighting to Enhanced and Anti-Aliasing to TAA. In each test, load
echo   the same save, light your lightsaber and look at the same spot. Then
echo   close kjk. This window asks what you saw, and the menu comes back.
echo.
echo   1  Nothing is changed. The broken squares should show.
echo   2  Smoke and glow are drawn over the whole screen.
echo   3  Smoke and glow start from an empty picture.
echo   4  Smoke does not fade out near walls and floors.
echo   5  Smoke and glow are drawn the simple way. Their colours look wrong.
echo   6  Close this window.
echo.
choice /c 123456 /n /m "  Type a number from 1 to 6: "
set "TEST=%errorlevel%"
if "%TEST%"=="0" goto done
if "%TEST%"=="6" goto done
if "%TEST%"=="2" set "KJK_LEGACY_BLEND=full"
if "%TEST%"=="3" set "KJK_LEGACY_BLEND=clear"
if "%TEST%"=="4" set "KJK_SOFT_PARTICLES=off"
if "%TEST%"=="5" set "KJK_LEGACY_BLEND=off"
echo.
echo   Test %TEST% is running. Close kjk when you have looked at the spot.
echo.
.\kjk.exe
set "ENDED=%errorlevel%"
echo.
echo   Test %TEST%: what happened to the broken squares?
echo.
choice /c GFSN /n /m "  G = gone, F = fewer, S = the same, N = I could not test it: "
set "KEY=%errorlevel%"
set "ANSWER=could not test"
if "%KEY%"=="1" set "ANSWER=gone"
if "%KEY%"=="2" set "ANSWER=fewer"
if "%KEY%"=="3" set "ANSWER=the same"
>>"%RESULTS%" echo Test %TEST%: %ANSWER% (kjk ended with code %ENDED%)
goto menu

:done
endlocal
