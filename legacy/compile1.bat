@echo off
echo Rozpoczynam kompilację...

:: Sprawdź, czy pyinstaller jest dostępny
where pyinstaller >nul 2>nul || (
    echo PyInstaller nie jest zainstalowany! Zainstaluj: pip install pyinstaller
    pause
    exit /b 1
)

:: Usuwamy stare foldery
if exist dist rd /s /q dist
if exist build rd /s /q build

:: Kompilacja z dołączonymi zasobami
pyinstaller --onedir --windowed ^
 --icon=icon.ico ^
 --name="PoE_Logbook_Accumulator" ^
 --add-data "templates;templates" ^
 --add-data "lang;lang" ^
 --add-data "rumors_db.json;." ^
 scanner.pyw

:: (opcjonalnie) dodatkowe kopiowanie, jeśli coś jeszcze potrzebujesz
if exist "dist\PoE_Logbook_Accumulator\icon.ico" (
    echo Pliki zasobów zostały wbudowane przez PyInstaller.
) else (
    echo Ręczne kopiowanie zapasowe...
    if exist templates xcopy /e /i "templates" "dist\PoE_Logbook_Accumulator\templates"
    if exist lang xcopy /e /i "lang" "dist\PoE_Logbook_Accumulator\lang"
    if exist rumors_db.json copy "rumors_db.json" "dist\PoE_Logbook_Accumulator\"
    copy "icon.ico" "dist\PoE_Logbook_Accumulator\"
)

echo.
echo Kompilacja zakończona! Pliki znajdziesz w folderze: dist\PoE_Logbook_Accumulator
pause