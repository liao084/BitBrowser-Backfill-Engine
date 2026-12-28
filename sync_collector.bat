@echo off
setlocal EnableExtensions DisableDelayedExpansion
chcp 65001 >nul
set "SOURCE=%~dp0_release\collector.exe"
if not exist "%SOURCE%" (
    echo [ERROR] 找不到 "%SOURCE%"
    pause
    exit /b 1
)
set /a UPDATED=0, FAILED=0
rem 仅同步采集器。旧部署须先用 GPUI 保存模式与维度。
for %%M in (dailyfill backfill dailyfill_by_week dailyfill_by_month backfill_by_week backfill_by_month) do (
    if exist "%~dp0%%M\" for /r "%~dp0%%M" %%F in (.env) do (
        if exist "%%~fF" (
            copy /b /y "%SOURCE%" "%%~dpFcollector.exe" >nul
            if errorlevel 1 (
                echo [ERROR] %%~dpF
                set /a FAILED+=1
            ) else (
                set /a UPDATED+=1
            )
        )
    )
)
echo 已更新 %UPDATED% 个客户，失败 %FAILED% 个。旧配置请先在 GPUI 保存后再运行。
pause
exit /b %FAILED%
