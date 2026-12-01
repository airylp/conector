@echo off
rem Prueba cada conexion de "conexiones" con cada Java de "javas" y cada driver
rem de "drivers", y abre el informe. Las contrasenas van en claves.txt.
setlocal
cd /d "%~dp0"
rem Configuracion aparte para no tocar la de conector instalado.
set "CONECTOR_CONFIG=%~dp0.config"
conector.exe --matriz "%~dp0" %*
if exist "%~dp0informe.html" start "" "%~dp0informe.html"
pause
