@echo off
setlocal
chcp 65001 >nul
set "ELECTRON_RUN_AS_NODE=1"
set "NODE_NO_WARNINGS=1"
"%~dp0..\dist\Codex-0.177.4\desktop\Codex Studio.exe" "%~dp0..\dist\Codex-0.177.4\desktop\resources\app\compact\console.cjs" updates --interactive
set "rc=%errorlevel%"
if not "%rc%"=="0" if not defined STUDIO_USAGE_NO_PAUSE pause
exit /b %rc%
