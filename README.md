# Klávesník

Malá desktopová aplikace napsaná v Rustu pro Windows, která za vás píše text rychlostí a s chybami, které si zvolíte. Vložte text nebo jej zachyťte z obrazovky pomocí OCR, stiskněte **Start**, klikněte do cílového okna a aplikace text postupně vypíše. Uživatelské rozhraní je v češtině a model překlepů předpokládá české rozložení klávesnice QWERTZ.

## Funkce

- **Ovládání rychlosti**: nastavte celkovou dobu psaní (v sekundách) nebo rychlost (počet znaků za minutu).
- **Přirozený režim**: nepravidelný rytmus, pauzy po interpunkci a zalomení řádků, pomalejší psaní znaků s diakritikou a velkých písmen a tři druhy překlepů (sousední klávesa, prohozená písmena, zdvojené písmeno). Vypnutím této funkce dosáhnete rovnoměrného rytmu.
- **Počet překlepů**: zvolte, kolik chyb má být vloženo. Překlepy se napíší a zůstanou v textu, neopravují se.
- **OCR ze obrazovky**: přetažením obdélníku označte libovolný text; rozpoznávání probíhá offline pomocí nástroje [Tesseract](https://github.com/tesseract-ocr/tesseract) s českými jazykovými daty. Volitelně lze spojovat zalomené řádky a odstraňovat dělení slov.
- **ESC** kdykoliv zastaví psaní, a to i uprostřed pauzy.

## Instalace (Windows 10/11)

Všechny příkazy jsou určeny pro **PowerShell**. Nejsou potřeba práva správce.

### 1. Rust

Nainstalujte Rust pomocí [rustup](https://rustup.rs/). Instalační program si vyžádá také nástroje MSVC Build Tools; ponechte výchozí volby.

```powershell
rustc --version
```

### 2. Získání zdrojového kódu

```powershell
git clone https://github.com/Kostidonk/klavesnik.git
cd klavesnik
```

### 3. Instalace Tesseractu (potřebná pouze pro OCR)

Psaní funguje i bez něj; tlačítko **OCR** jej však vyžaduje.

1. Stáhněte instalační program pro Windows z [verze UB Mannheim](https://github.com/UB-Mannheim/tesseract/wiki).
2. V instalačním programu otevřete **Additional language data** a zaškrtněte **Czech**.
3. Ponechte výchozí složku `C:\Program Files\Tesseract-OCR`. Klávesník ji tam automaticky najde. Pokud jste zvolili jinou, přidejte ji do proměnné prostředí `PATH` a otevřete nový terminál.

Ověřte instalaci (výstup musí obsahovat `ces`):

```powershell
& "C:\Program Files\Tesseract-OCR\tesseract.exe" --list-langs
```

### 4. Sestavení a spuštění

```powershell
cargo run --release
```

Hotový program je potom v `target\release\klavesnik.exe` a lze jej spouštět samostatně (bez konzolového okna). Python ani virtuální prostředí už nejsou potřeba.

## Řešení problémů

| Problém | Řešení |
| --- | --- |
| `cargo` není rozpoznán jako příkaz | Otevřete nový terminál po instalaci Rustu, případně spusťte instalaci znovu. |
| `linker 'link.exe' not found` | Doinstalujte **Build Tools for Visual Studio** s komponentou *Desktop development with C++*. |
| Chyba OCR týkající se Tesseractu nebo `ces` | Zopakujte krok 3 a ujistěte se, že byla zaškrtnuta čeština. |
| Do okna se nic nepíše | Windows blokuje zadávání vstupu do oken spuštěných s právy správce. Spusťte jako správce také Klávesník. |

## Poznámky

- Primárně Windows: globální ESC (funguje i v cílovém okně) je implementován přes WinAPI. Na jiných systémech program sestavitelný je, ale ESC zastaví psaní jen v okně Klávesníku.
- OCR snímá pouze **primární monitor**.
- Psaní do jiných aplikací může být v rozporu s pravidly některých webových stránek, zkoušek a her. Používejte aplikaci zodpovědně.

## Soubory

| Soubor | Účel |
| --- | --- |
| `src/main.rs` | Grafické rozhraní (egui) a výběr oblasti obrazovky |
| `src/psani.rs` | Plánování psaní, generování překlepů a časování |
| `src/ocr.rs` | Rozhraní pro Tesseract a rekonstrukce textu |
| `Cargo.toml` | Závislosti a nastavení sestavení |

Testy: `cargo test` (živý test OCR: `KLAV_OCR_IMG=obrazek.png cargo test live -- --ignored`).
