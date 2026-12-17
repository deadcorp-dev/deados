@echo off
python -B "%~dp0scripts\deadctl.py" %*
exit /b %errorlevel%
