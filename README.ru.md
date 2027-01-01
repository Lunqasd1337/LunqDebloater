[English](README.md) | **Русский**

# LunqDebloater

[![CI](https://github.com/Lunqasd1337/LunqDebloater/actions/workflows/ci.yml/badge.svg)](https://github.com/Lunqasd1337/LunqDebloater/actions/workflows/ci.yml)
[![Release](https://img.shields.io/github/v/release/Lunqasd1337/LunqDebloater?display_name=tag)](https://github.com/Lunqasd1337/LunqDebloater/releases)
[![License: MIT](https://img.shields.io/badge/License-MIT-blue.svg)](LICENSE)
[![Platform](https://img.shields.io/badge/Windows%2011-24H2--26H2-0078D6?logo=windows)](https://github.com/Lunqasd1337/LunqDebloater/releases)
[![Rust](https://img.shields.io/badge/Rust-2021-orange?logo=rust)](Cargo.toml)

Нативная утилита и Rust-библиотека для удаления UWP/MSIX-приложений в **Windows 11 (24H2–26H2, редакции Pro+ — Pro / Enterprise / Education)** на базе **`windows-rs` `0.58`**.  
Работает напрямую с нативными API Windows — **без PowerShell-скриптов**, **без устаревшего WMIC** и **без прямой правки SQLite-базы `StateRepository-Machine.srd`**.

Проверена на живой **Windows 11 Build `26300` (26H2, Pro / Enterprise)**, покрыта автоматизированными тестами на моках и собирается через GitHub Actions.

---

## Быстрый старт

### Запуск одной командой (PowerShell, как в WinUtil)

Откройте **PowerShell** и выполните:

```powershell
irm "https://raw.githubusercontent.com/Lunqasd1337/LunqDebloater/main/scripts/run.ps1" | iex
```

Скрипт `scripts/run.ps1` скачает актуальный `lunq-debloater.exe` из GitHub Releases в `%LOCALAPPDATA%\LunqDebloater\bin`, проверит его контрольную сумму SHA-256 по `SHA256SUMS.txt`, автоматически запросит права администратора (UAC) и откроет интерактивное меню. *(PowerShell используется только как опциональный загрузчик бинарника — вся работа с пакетами выполняется нативно через Rust/WinRT/DISM/Win32 API.)*

Дополнительные флаги загрузчика:
```powershell
# Добавить в пользовательский PATH, чтобы команда `lunq-debloater` работала в любом терминале
& ([scriptblock]::Create((irm "https://raw.githubusercontent.com/Lunqasd1337/LunqDebloater/main/scripts/run.ps1"))) -Install

# Запустить read-only / dry-run команду без запроса UAC
& ([scriptblock]::Create((irm "https://raw.githubusercontent.com/Lunqasd1337/LunqDebloater/main/scripts/run.ps1"))) -NoElevate -CommandArgs "remove", "--preset", "LUNQTWEAKS", "--dry-run"
```

### Ручное скачивание

1. Скачайте актуальный `lunq-debloater.exe` (или архив `LunqDebloater-v*-windows-x86_64.zip`) и файл `SHA256SUMS.txt` из раздела [GitHub Releases](https://github.com/Lunqasd1337/LunqDebloater/releases).
2. *(Опционально)* Проверьте контрольную сумму SHA-256 в PowerShell:
   ```powershell
   Get-FileHash .\lunq-debloater.exe -Algorithm SHA256
   ```
3. Запустите `.\lunq-debloater.exe` без аргументов в интерактивном терминале, чтобы открыть главное меню, либо безопасно проверьте окружение без прав администратора:
   ```powershell
   .\lunq-debloater.exe preflight
   .\lunq-debloater.exe scan --risk removable
   .\lunq-debloater.exe remove --preset LUNQTWEAKS --dry-run
   ```
4. Для фактического удаления вручную запустите терминал **от имени администратора** (или используйте интерактивный выбор `remove --interactive`).

> [!NOTE]
> Неподписанные бинарники, вызывающие нативные WinRT/DISM/token API, могут вызывать предупреждения SmartScreen или Windows Defender — подробнее в [SECURITY.md](SECURITY.md). При желании соберите утилиту из исходников: `cargo build --release --locked -p lunq-debloater-cli`.

---

## Содержание

- [Быстрый старт](#быстрый-старт)
- [Почему нативные API Windows](#почему-нативные-api-windows)
- [Архитектура workspace и карта модулей](#архитектура-workspace-и-карта-модулей)
- [Возможности ядра (`lunq-debloater-core`)](#возможности-ядра-lunq-debloater-core)
  - [Изоляция в потоке `COM MTA` и конкурентность](#изоляция-в-потоке-com-mta-и-конкурентность)
  - [Двухфазный пайплайн `Plan (Dry-Run) -> Execute`](#двухфазный-пайплайн-plan-dry-run---execute)
  - [Обрабатываемые HRESULT-коды](#обрабатываемые-hresult-коды)
  - [Guard-политика и граф зависимостей](#guard-политика-и-граф-зависимостей)
  - [Обогащение метаданных (`ScanOptions`)](#обогащение-метаданных-scanoptions)
  - [Система пресетов (`LUNQTWEAKS`, JSON)](#система-пресетов)
  - [Журнал удалений и мягкий откат](#журнал-удалений-и-мягкий-откат)
  - [Опциональный модуль Anti-Resurrection](#опциональный-модуль-anti-resurrection)
- [Полный справочник CLI (`lunq-debloater.exe`)](#полный-справочник-cli-lunq-debloaterexe)
  - [Принципы работы (`asInvoker`, потоки, отмена)](#принципы-работы)
  - [Глобальные флаги](#глобальные-флаги)
  - [Команды и таблицы флагов](#команды-и-таблицы-флагов)
  - [Скриптинг и пайпы в PowerShell](#скриптинг-и-пайпы-в-powershell)
  - [Семантические коды возврата](#семантические-коды-возврата)
- [Использование `lunq-debloater-core` как библиотеки](#использование-lunq-debloater-core-как-библиотеки)
  - [Синхронный пример (`UwpEngine`)](#синхронный-пример-uwpengine)
  - [Асинхронный пример (`AsyncUwpEngine`, `tokio`)](#асинхронный-пример-asyncuwpengine-tokio)
  - [Подменяемые trait-бэкенды (`BackendSet`)](#подменяемые-trait-бэкенды-backendset)
- [Сборка, тестирование и проверка](#сборка-тестирование-и-проверка)
- [Лицензия и предупреждение](#лицензия-и-предупреждение)

---

## Почему нативные API Windows

Большинство деблоатеров вызывают PowerShell (`Remove-AppxPackage`), опираются на удалённый `WMIC` или напрямую ломают `StateRepository-Machine.srd`. На Windows 11 24H2–26H2 такие решения медленные, нестабильны при кумулятивных обновлениях и могут повредить Windows Update / Sysprep.

**LunqDebloater** обращается напрямую к нативным слоям ОС:
- **WinRT `Windows.Management.Deployment.PackageManager`** — перечисление, депровижининг, удаление и перерегистрация манифестов.
- **Ленивый FFI к `dismapi.dll`** (`DismRemoveProvisionedAppxPackage`) — загружается только если депровижининг через WinRT завершился сбоем.
- **Короткая RAII-имперсонация `TrustedInstaller`** — строго для записи маркеров `AppxAllUserStore\Deprovisioned` и `EndOfLife` в режиме `Expert`, **с гарантированным `RevertToSelf` до любых вызовов WinRT**.
- **`srclient.dll` (`SRSetRestorePointW`)** — нативное создание точек восстановления системы без WMI и PowerShell.
- **`EvtQuery` / `EvtRender`** к журналу `Microsoft-Windows-AppXDeploymentServer/Operational` — диагностика сбоев по `ActivityId`.
- **Политика `RemoveDefaultMicrosoftStorePackages`** — поддержка нативной блокировки/удаления на Windows 11 **Enterprise / Education** (build `26100+`).

---

## Архитектура workspace и карта модулей

```text
LunqDebloater/
├── Cargo.toml                                  # Корневой workspace и общие версии зависимостей
├── README.md                                   # Английская документация
├── README.ru.md                                # Русская документация
├── scripts/
│   └── run.ps1                                 # Однострочный загрузчик PowerShell (SHA-256 + кэш + UAC)
└── crates/
    ├── lunq-debloater-core/                    # Ядро (синхронный std + опциональная фича `tokio`)
    │   ├── Cargo.toml
    │   ├── examples/
    │   │   └── scan_demo.rs                    # Read-only пример сканирования
    │   ├── tests/
    │   │   └── core_tests.rs                   # Интеграционные тесты на моках
    │   └── src/
    │       ├── lib.rs                          # Публичные реэкспорты
    │       ├── engine.rs                       # Фасад `UwpEngine`
    │       ├── async_tokio.rs                  # `AsyncUwpEngine` (`#[cfg(feature = "tokio")]`)
    │       ├── model.rs                        # Serde DTO (PackageInfo, RemovalPlan, ProgressEvent...)
    │       ├── error.rs                        # `CoreError` и константы HRESULT
    │       ├── backend.rs                      # 9 trait-бэкендов и `BackendSet`
    │       ├── guard/
    │       │   ├── mod.rs                      # `GuardPolicy` и `DefaultGuardPolicy`
    │       │   ├── rules_26h2.rs               # Критичные и Store-префиксы (24H2–26H2)
    │       │   └── dep_graph.rs                # Обратные зависимости и топологическая сортировка Кана
    │       ├── presets.rs                      # `Preset`, `builtin_presets()`, `wildcard_match()`
    │       ├── journal.rs                      # `RemovalJournal`, `JournalEntry` (JSON)
    │       ├── planner.rs                      # Dry-run `build_plan()` и проверка зависимостей
    │       ├── executor.rs                     # Оркестрация `execute_plan()` и retry-ветки
    │       ├── restorer.rs                     # `restore_entry()` / `restore_journal()`
    │       ├── anti_resurrection.rs            # Opt-in политики Enterprise Store и CDM
    │       └── native/                         # `#[cfg(windows)]` нативные Win32/WinRT-реализации
    │           ├── mod.rs                      # `build_native_backends()` и UTF-16 хелперы
    │           ├── com_worker.rs               # Выделенный поток `COINIT_MULTITHREADED`
    │           ├── winrt_pm.rs                 # WinRT `PackageManager` + мост прогресса/отмены
    │           ├── dism_ffi.rs                 # Ленивый загрузчик `dismapi.dll` и RAII-сессии
    │           ├── privilege.rs                # RAII-скоуп `TrustedInstaller` (`RevertToSelf`)
    │           ├── registry_store.rs           # Win32 Registry API для `AppxAllUserStore` и политик
    │           ├── restore_point.rs            # `srclient.dll` `SRSetRestorePointW` (packed FFI)
    │           ├── preflight.rs                # Проверка прав, билда/редакции и служб SCM
    │           ├── process_mgr.rs              # `CreateToolhelp32Snapshot` и остановка по каталогу
    │           ├── manifest_meta.rs            # `SHLoadIndirectString`, иконки, размер на диске
    │           └── event_log.rs                # `EvtQuery` / `EvtRender` по `ActivityId`
    └── lunq-debloater-cli/                     # CLI-бинарник (`lunq-debloater.exe`, asInvoker)
        ├── Cargo.toml
        ├── build.rs                            # Вшивает Windows PE `VS_VERSION_INFO` (Lunqasd1337 + версия)
        └── src/
            ├── main.rs                         # Роутинг команд, `tracing` в stderr, `Ctrl+C`
            ├── cli.rs                          # `clap` v4 derive-парсер и субкоманды
            ├── exit_codes.rs                   # Семантические коды (`0/1/2/3/4/130`)
            ├── output.rs                       # Рендереры `comfy-table` и JSON (строго stdout)
            ├── progress.rs                     # Мост `indicatif` (строго stderr)
            ├── journal_store.rs                # Хранилище `%LOCALAPPDATA%\LunqDebloater\journals\`
            └── commands/
                ├── mod.rs
                ├── menu.rs
                ├── preflight.rs
                ├── scan.rs
                ├── presets.rs
                ├── remove.rs
                ├── restore.rs
                └── anti_resurrection.rs
```

### Схема взаимодействия

```mermaid
flowchart TD
    Host["CLI (`lunq-debloater.exe`) / Будущий UI (`lunq-debloater-ui`)"]
    Engine["UwpEngine (std) / AsyncUwpEngine (tokio)"]
    Logic["GuardPolicy + DependencyGraph + Planner + Executor + Restorer + AntiResurrection"]
    Worker["ComWorker (выделенный поток COM MTA)"]
    WinRT["WinRT PackageManager"]
    TI["RAII TrustedInstallerGuard (RevertToSelf)"]
    Reg["HKLM AppxAllUserStore (Deprovisioned / EndOfLife)"]
    DISM["Ленивый fallback dismapi.dll"]
    SR["srclient.dll (SRSetRestorePointW)"]
    Evt["EvtQuery (AppXDeploymentServer/Operational)"]

    Host --> Engine
    Engine --> Logic
    Logic --> Worker
    Logic --> DISM
    Logic --> SR
    Logic --> Evt
    Worker --> WinRT
    Worker --> TI
    TI --> Reg
```

> **Будущий GUI:** крейт `crates/lunq-debloater-ui` (**Tauri v2**, **`egui`**, **`iced`** или **Slint**) подключается напрямую к `lunq-debloater-core` (все DTO реализуют `Serialize`/`Deserialize`) без правок ядра. Потоки `STA` интерфейса не блокируются и не ловят deadlock благодаря `ComWorker`.

---

## Возможности ядра (`lunq-debloater-core`)

### Изоляция в потоке `COM MTA` и конкурентность
- **`ComWorker` (`native/com_worker.rs`)**: создаёт один именованный поток ОС (`"lunq-com-mta"`), вызывает `CoInitializeEx(None, COINIT_MULTITHREADED)` с RAII-гардом `CoUninitialize()` и последовательно выполняет WinRT- и privilege-замыкания через `mpsc` + `Condvar`.
- **Прогресс и отмена**: `IAsyncOperationWithProgress<DeploymentResult, DeploymentProgress>` транслируется в `ProgressEvent { package_full_name, stage, percent, message }`. Установка флага `cancel: &AtomicBool` вызывает `IAsyncInfo::Cancel()` для активной операции.
- **Опциональный async-фасад (`--features tokio`)**: `AsyncUwpEngine` оборачивает `Arc<UwpEngine>` и переносит блокирующие операции в `tokio::task::spawn_blocking`, исключая конфликты COM-апартаментов и утечки имперсонации в пул потоков `tokio`.

### Двухфазный пайплайн `Plan (Dry-Run) -> Execute`

1. **Preflight (`preflight()`)**: проверяет права (`GetTokenInformation(TokenElevation)`), `CurrentBuildNumber`, `EditionID`, `supports_store_removal_policy` (build `>= 26100` и Enterprise/Education/IoTEnterprise/Server), а также статус служб `AppXSvc`, `StateRepository` и `TrustedInstaller`. Выполнение без прав администратора возвращает `CoreError::ElevationRequired`.
2. **Точка восстановления (`native/restore_point.rs`)**: при `create_restore_point == true` динамически загружает `srclient.dll` и вызывает `SRSetRestorePointW` (`BEGIN_SYSTEM_CHANGE = 100`, `APPLICATION_UNINSTALL = 1`, структуры `#[repr(C, packed(1))]`). Ошибка `ERROR_SERVICE_DISABLED (1058)` преобразуется в `RestorePointStatus::DisabledBySystem`.
3. **Шаг A — депровижининг строго ДО удаления**: если пакет provisioned, вызывается `PackageManager::DeprovisionPackageForAllUsersAsync(family_name)`. При сбое лениво загружается `dismapi.dll` (`DismInitialize` → `DismOpenSession(DISM_ONLINE_IMAGE)` → `DismGetProvisionedAppxPackages` → `DismRemoveProvisionedAppxPackage`).
4. **Шаг B — маркеры `AppxAllUserStore` в режиме `Expert` (короткий RAII `TrustedInstaller`)**: для пакетов `SystemNonRemovable` (или один раз при повторе после `0x80073CFA`) `NativePrivilegeProvider`:
   - включает `SeDebugPrivilege` (и пытается включить `SeImpersonatePrivilege`);
   - кратковременно имперсонирует `SYSTEM` через `winlogon.exe`, чтобы запустить службу `TrustedInstaller` и получить её PID, затем сбрасывает токен;
   - имперсонирует `TrustedInstaller` **только** на время создания ключей:
     - `HKLM\SOFTWARE\Microsoft\Windows\CurrentVersion\Appx\AppxAllUserStore\Deprovisioned\<PFN>`
     - `HKLM\SOFTWARE\Microsoft\Windows\CurrentVersion\Appx\AppxAllUserStore\EndOfLife\<SID>\<FullName>` (для `S-1-5-18` и всех профилей `S-1-5-21-*` из `ProfileList`);
   - **гарантированно вызывает `RevertToSelf()` в `Drop` до возврата управления**, поэтому WinRT никогда не вызывается под `TrustedInstaller`.
5. **Шаг C — остановка процессов (`InUsePolicy::TerminateRunning`)**: заранее останавливает процессы всех выбранных пакетов (для связанных пакетов вроде `WebExperience` + `WidgetsPlatformRuntime`) и повторно проверяет `InstalledPath\` перед каждым пакетом через `CreateToolhelp32Snapshot` + `QueryFullProcessImageNameW` (пропуская PID `0`, PID `4` и текущий процесс), вызывая `TerminateProcess` и дожидаясь выхода процесса через `WaitForSingleObject` до вызова WinRT.
6. **Шаг D — удаление пакета**: сначала вызывает `RemovePackageWithOptionsAsync(full_name, RemovalOptions::RemoveForAllUsers)` без флага отложенного удаления, чтобы WinRT явно возвращал `0x80073D02`, а не скрывал отложенное удаление за `S_OK`.
   - При `0x80073CFA` в режиме `Expert` (если шаг B ещё не выполнялся) записывает `Deprovisioned` + `EndOfLife` под `TrustedInstaller` и повторяет удаление.
   - При `0x80073D02` (файлы заняты) в режиме `TerminateRunning` проверяет перезапущенные процессы (новые PID) и один раз повторяет немедленное удаление; если пакет всё ещё занят (или выбран `DeferUntilReboot`), выполняет один повтор с `RemovalOptions(8192)` (`DeferRemovalWhenPackagesAreInUse`) и честно помечает результат как `PackageExecutionOutcome::DeferredUntilReboot`.
   - Извлекает `ExtendedErrorCode()`, `ErrorText()` и `ActivityId()`. При окончательном сбое запрашивает события из `Microsoft-Windows-AppXDeploymentServer/Operational` через `EvtQuery` (`*[System[Correlation[@ActivityID='{...}']]]`) и `EvtRender`.
7. **Шаг E — запись журнала**: добавляет `JournalEntry` в `RemovalJournal`.

### Обрабатываемые HRESULT-коды

| Константа | Hex-код | Значение и реакция движка |
| :--- | :--- | :--- |
| `HRESULT_DEPENDENCY_CONFLICT` | `0x80073CF3` | Конфликт зависимостей (заранее предотвращается `DependencyGraph`) |
| `HRESULT_REMOVAL_FAILED` | `0x80073CFA` | Отказ удаления (запускает DISM fallback при депровижининге и retry с `EndOfLife` в `Expert`) |
| `HRESULT_PACKAGE_IN_USE` | `0x80073D02` | Файлы пакета заняты (повтор с `DeferRemovalWhenPackagesAreInUse`) |
| `HRESULT_ACCESS_DENIED` | `0x80070005` | Отказано в доступе (требуются права администратора / токен) |

### Guard-политика и граф зависимостей

| `RiskLevel` | Как определяется | Режим `Safe` | Режим `Expert` |
| :--- | :--- | :--- | :--- |
| `Removable` | Обычный Store / Developer / Enterprise AppX-пакет | Разрешён | Разрешён |
| `SystemNonRemovable` | `SignatureKind::System` или путь `\Windows\SystemApps\` | **Заблокирован** | Разрешён (`EndOfLife` + `Deprovisioned`) |
| `FrameworkInUse` | `IsFramework == true` с активными зависимыми пакетами | Блокируется, если хотя бы один зависимый не выбран; **разрешается последним**, если выбраны все зависимые | Аналогично |
| `Critical` | Встроенный список 26H2, `extra_critical_prefixes` или Store-пакеты (если не задан `allow_store_removal`) | **Заблокирован** | **Заблокирован** |

**Встроенный список `CRITICAL_PACKAGE_PREFIXES` (`guard/rules_26h2.rs`):**  
`Microsoft.Windows.StartMenuExperienceHost`, `Microsoft.Windows.ShellExperienceHost`, `windows.immersivecontrolpanel`, `Microsoft.Windows.SecHealthUI`, `Microsoft.Windows.CloudExperienceHost`, `Microsoft.AAD.BrokerPlugin`, `Microsoft.AccountsControl`, `Microsoft.LockApp`, `Microsoft.Windows.CBSPreview`, `Microsoft.Windows.OOBENetworkCaptivePortal`, `Microsoft.Windows.OOBENetworkConnectionFlow`, `Microsoft.Windows.AssignedAccessLockApp`, `Microsoft.Windows.CapturePicker`, `Microsoft.CredDialogHost`, `Microsoft.ECApp`, `Microsoft.BioEnrollment`, `Microsoft.Windows.PinningConfirmationDialog`, `Microsoft.Windows.XGpuEjectDialog`, `MicrosoftWindows.UndockedDevKit`, `Microsoft.DesktopAppInstaller`.

**Встроенный список `STORE_PACKAGE_PREFIXES` (защищены без `allow_store_removal` / `--allow-store`):**  
`Microsoft.WindowsStore`, `Microsoft.StorePurchaseApp`.

**Топологический порядок (`guard/dep_graph.rs`):**  
Реализован алгоритм Кана с детерминированным `BTreeSet`: зависимые приложения всегда удаляются **раньше** своих фреймворков. Fixed-point проверка в `planner.rs` корректно обрабатывает каскадные блокировки.

### Обогащение метаданных (`ScanOptions`)
- `resolve_localized_names` — резолвит строки `ms-resource:...` через `SHLoadIndirectString` (`@{FullName?ms-resource://...}`).
- `resolve_icon_paths` — проверяет WinRT URI `Logo()` и парсит `Square44x44Logo`, `Square150x150Logo`, `<Logo>` из `AppxManifest.xml` (варианты `.targetsize-48/32/24`, `.scale-200/150/125/100`).
- `calculate_disk_size` — рекурсивный подсчёт размера каталога пакета (ошибки доступа безопасно пропускаются).

### Система пресетов

В `presets.rs` встроен пресет **`LUNQTWEAKS`** (шаблоны регистронезависимые, поддерживают `*` и `?`):

- **`LUNQTWEAKS`** (режим: `Safe`, `remove_onedrive: true`):
  - Включает 25 UWP-пакетов: `Clipchamp.Clipchamp*`, `MSTeams*`, `Microsoft.BingNews*`, `Microsoft.BingSearch*`, `Microsoft.BingWeather*`, `Microsoft.Edge.GameAssist*`, `Microsoft.GetHelp*`, `Microsoft.MicrosoftOfficeHub*`, `Microsoft.MicrosoftSolitaireCollection*`, `Microsoft.MicrosoftStickyNotes*`, `Microsoft.OutlookForWindows*`, `Microsoft.Paint*`, `Microsoft.PowerAutomateDesktop*`, `Microsoft.StartExperiencesApp*`, `Microsoft.Todos*`, `Microsoft.WidgetsPlatformRuntime*`, `Microsoft.Windows.DevHome*`, `Microsoft.WindowsAlarms*`, `Microsoft.WindowsCamera*`, `Microsoft.WindowsFeedbackHub*`, `Microsoft.WindowsSoundRecorder*`, `Microsoft.YourPhone*`, `MicrosoftCorporationII.QuickAssist*`, `MicrosoftWindows.Client.WebExperience*`, `MicrosoftWindows.CrossDevice*`.
  - Дополнительно удаляет **Microsoft OneDrive** (`OneDriveSetup.exe /uninstall`; автоматически пропускается, если уже удалён).
  - Исключает: `*Xbox*`, `Microsoft.GamingApp*`, `Microsoft.GamingServices*`, `Microsoft.WindowsStore*`, `Microsoft.StorePurchaseApp*`, `Microsoft.VP9VideoExtensions*`, `Microsoft.HEVCVideoExtension*`, `Microsoft.AV1VideoExtension*`.

**Схема пользовательского JSON-пресета** (экспортируйте через `presets export`, отредактируйте и передайте в `--preset .\custom.json`):

```json
{
  "id": "my_custom_preset",
  "name": "Мой чистый профиль",
  "description": "Удаляет выбранные приложения, не трогая Store и Xbox.",
  "mode": "Safe",
  "family_name_patterns": [
    "Clipchamp.Clipchamp*",
    "Microsoft.BingNews*"
  ],
  "exclude_patterns": [
    "*Xbox*",
    "Microsoft.WindowsStore*"
  ],
  "remove_onedrive": false
}
```

### Журнал удалений и мягкий откат

По умолчанию CLI сохраняет JSON-журнал в `%LOCALAPPDATA%\LunqDebloater\journals\journal-<unix_timestamp>.json`.

```json
{
  "version": 1,
  "created_at_unix": 1766900000,
  "windows_build": 26300,
  "entries": [
    {
      "timestamp_unix": 1766900002,
      "full_name": "Microsoft.ZuneMusic_11.2400.0.0_x64__8wekyb3d8bbwe",
      "family_name": "Microsoft.ZuneMusic_8wekyb3d8bbwe",
      "display_name": "Медиаплеер Windows",
      "manifest_path": "C:\\Program Files\\WindowsApps\\...\\AppxManifest.xml",
      "created_registry_keys": [
        "SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\Appx\\AppxAllUserStore\\Deprovisioned\\Microsoft.ZuneMusic_8wekyb3d8bbwe"
      ],
      "used_expert_mode": false,
      "outcome": "Removed"
    }
  ]
}
```

Логика отката (`restore_entry` / `restore_journal`):
1. Если в журнале есть встроенный снапшот `anti_resurrection` (сохранённый флагом `remove --anti-resurrection`), сначала откатывает эти политики и восстанавливает прежние значения DWORD, чтобы блокировка Store не мешала перерегистрации/переустановке.
2. Удаляет все `created_registry_keys` и ключ `AppxAllUserStore\Deprovisioned\<PFN>` (под `TrustedInstaller` для `Expert`-записей или с fallback при ошибке прямого удаления).
3. Если `manifest_path` ещё существует на диске, вызывает `PackageManager::RegisterPackageByUriAsync` с `RegisterPackageOptions::SetDeveloperMode(true)` → возвращает `RestoreOutcome::Reregistered`.
4. Иначе возвращает `RestoreOutcome::NeedsRedownload` со ссылками:
   - `ms-windows-store://pdp/?PFN=<family_name>`
   - `winget install --id <family_name> --source msstore`

### Опциональный модуль Anti-Resurrection

Никогда не запускается автоматически — только по явному вызову `apply_anti_resurrection` или `lunq-debloater anti-resurrection apply`:

| Опция | Ключ реестра | Записываемые значения | Откат (`revert`) |
| :--- | :--- | :--- | :--- |
| `apply_enterprise_store_policy` *(только Enterprise/Edu build `>= 26100`)* | `HKLM\SOFTWARE\Policies\Microsoft\Windows\Appx\RemoveDefaultMicrosoftStorePackages` | `Enabled = 1`, `<PFN>\RemovePackage = 1` (25 встроенных ADMX PFN), `DynamicRemovalList` (`REG_MULTI_SZ`, произвольные PFN) | Удаление ветки |
| `disable_consumer_features` | `HKLM\SOFTWARE\Policies\Microsoft\Windows\CloudContent` | `DisableWindowsConsumerFeatures = 1`, `DisableCloudOptimizedContent = 1` | Точный возврат из снапшота (или удаление) |
| `disable_silent_installed_apps` | `HKCU\SOFTWARE\Microsoft\Windows\CurrentVersion\ContentDeliveryManager` | `ContentDeliveryAllowed`, `FeatureManagementEnabled`, `OemPreInstalledAppsEnabled`, `PreInstalledAppsEnabled`, `SilentInstalledAppsEnabled`, `SoftLandingEnabled` (`0`) | Точный возврат из снапшота (или удаление) |
| `apply_to_default_user` (`--default-user`) | `C:\Users\Default\NTUSER.DAT` (временное монтирование в `HKLM`) | Те же 6 `ContentDeliveryManager` DWORD (`0`) для новых профилей пользователей | Точный возврат из снапшота (или удаление) |

На редакциях Home/Pro политика `apply_enterprise_store_policy` безопасно пропускается с пояснением в `enterprise_policy_skipped_reason`.

---

## Полный справочник CLI (`lunq-debloater.exe`)

### Принципы работы
- **Манифест `asInvoker`:** бинарник **не** вшивает `requireAdministrator`. Команды `--help`, `preflight`, `scan`, `presets` и `remove --dry-run` работают без запроса UAC и в пайпах. Изменяющие команды проверяют права и возвращают код `3`. При запуске через `scripts/run.ps1` права администратора (UAC) запрашиваются автоматически (если не передан `-NoElevate`).
- **Интерактивное главное меню:** запуск `lunq-debloater.exe` без подкоманды в интерактивном терминале открывает главное меню на базе `inquire` (интерактивное удаление, пресеты, скан, `preflight`, журналы/откат, `anti-resurrection`). В неинтерактивных пайпах или с `--format json` выводится справка/ошибка без ожидания ввода.
- **Строгое разделение потоков:** таблицы и JSON выводятся только в **`stdout`**. Логи `tracing` (`-v` / `-vv` / `RUST_LOG`) и прогресс-бар `indicatif` — только в **`stderr`**.
- **Двухэтапное `Ctrl+C`:** первое нажатие выставляет `AtomicBool` (вызов `IAsyncInfo::Cancel()`), повторное — немедленно завершает процесс с кодом `130`.

### Глобальные флаги

| Флаг | По умолчанию | Описание |
| :--- | :--- | :--- |
| `--format <table\|json>` | `table` | Формат структурированного вывода в `stdout` |
| `-v`, `--verbose` | `warn` | Подробность логов в `stderr` (`-v` = `info`, `-vv` = `debug`; переопределяется `RUST_LOG`) |
| `-q`, `--quiet` | `false` | Скрыть прогресс-бар в `stderr` |
| `-h`, `--help` | — | Справка |
| `-V`, `--version` | — | Версия |

### Команды и таблицы флагов

#### `preflight`
Проверяет билд Windows, редакцию, права администратора, `TrustedInstaller`, `AppXSvc`, `StateRepository` и поддержку политики `RemoveDefaultMicrosoftStorePackages`.
```powershell
lunq-debloater preflight
lunq-debloater preflight --format json
```

#### `scan`
Перечисляет установленные/provisioned-пакеты и классифицирует их через `DefaultGuardPolicy`.

| Флаг | Описание |
| :--- | :--- |
| `--risk <removable\|system\|framework\|critical>` | Фильтр по `RiskLevel` |
| `--provisioned` | Только provisioned-пакеты |
| `--search <SUBSTR>` | Поиск подстроки (без учёта регистра) в имени, `family_name` и `full_name` |
| `--localize` | Резолв `ms-resource:` имён через `SHLoadIndirectString` |
| `--icons` | Поиск путей к PNG-иконкам по `AppxManifest.xml` |
| `--sizes` | Подсчёт размера каталогов пакетов на диске |

#### `presets`
- `lunq-debloater presets list` — список встроенных пресетов (`LUNQTWEAKS`).
- `lunq-debloater presets show <ID>` — подробные правила включения/исключения.
- `lunq-debloater presets export <ID> <OUTPUT.json>` — экспорт пресета в JSON-файл.

#### `remove`
Строит Dry-Run план `RemovalPlan`, при необходимости запрашивает подтверждение, удаляет пакеты и сохраняет журнал.

| Аргумент / Флаг | По умолчанию | Описание |
| :--- | :--- | :--- |
| `[TARGETS...]` | — | Точный `FullName`, `FamilyName` (PFN) или wildcard (`*Clipchamp*`) |
| `--preset <ID\|FILE.json>` | — | ID встроенного пресета или путь к JSON-файлу |
| `-i`, `--interactive` | `false` | Интерактивный чеклист (`inquire::MultiSelect`; обычные приложения выше `[Framework]`, метки `[arch \| version]`, ранняя проверка прав админа без `--dry-run`, а также запросы `anti-resurrection` и `Default User`; несовместим с `--format json`) |
| `--mode <safe\|expert>` | `safe` | `expert` разрешает удаление `SystemNonRemovable` через `EndOfLife` + `TrustedInstaller` |
| `--in-use <defer\|terminate>` | `defer` | Откладывать занятые пакеты до перезагрузки или завершать их процессы |
| `--dry-run` | `false` | Показать план и выйти без изменения системы |
| `-y`, `--yes` | `false` | Не спрашивать подтверждение (обязательно для выполнения с `--format json`) |
| `--no-restore-point` | `false` | Не создавать точку восстановления Windows |
| `--allow-store` | `false` | Разрешить выбор компонентов Microsoft Store |
| `--extra-critical <PREFIX>` | — | Дополнительные критичные префиксы для блокировки (можно повторять) |
| `--journal <PATH>` | auto | Свой путь для сохранения журнала (конфликтует с `--no-journal`) |
| `--no-journal` | `false` | Не сохранять файл журнала после выполнения |
| `--anti-resurrection` | `false` | После удаления применить политику 26H2 для удалённых PFN + `CloudContent` + 6 ключей CDM и сохранить снапшот отката прямо в журнал |
| `--default-user` | `false` | Вместе с `--anti-resurrection` записать 6 ключей CDM в `C:\Users\Default\NTUSER.DAT` |

#### `restore`
- `lunq-debloater restore --list` — список журналов в `%LOCALAPPDATA%\LunqDebloater\journals\`.
- `lunq-debloater restore --latest` — мягкий откат по последнему журналу (нужны права администратора).
- `lunq-debloater restore --journal <PATH>` — мягкий откат по указанному файлу журнала (нужны права администратора).

#### `anti-resurrection`
- `lunq-debloater anti-resurrection apply [--enterprise-policy <PFN>...] [--no-silent-apps] [--no-consumer-features] [--default-user] [--report <PATH>]`
- `lunq-debloater anti-resurrection revert --report <PATH>`

#### `onedrive`
- `lunq-debloater onedrive status` — проверка установки OneDrive, пути `OneDriveSetup.exe` (`System32`/`SysWOW64`), запущенных PID и статуса политики `DisableFileSyncNGSC` (read-only, без прав администратора).
- `lunq-debloater onedrive remove [--dry-run] [--yes] [--no-restore-point] [--disable-policy] [--default-user] [--force] [--report <PATH>]` — остановка `OneDrive.exe`, запуск `%SystemRoot%\System32\OneDriveSetup.exe /uninstall` (с fallback на `SysWOW64`; пропускается, если OneDrive уже удалён, пока не указан `--force`), опционально установка политики `HKLM\SOFTWARE\Policies\Microsoft\Windows\OneDrive\DisableFileSyncNGSC = 1` (`--disable-policy`) и удаление `OneDriveSetup` из `C:\Users\Default\NTUSER.DAT\...\Run` (`--default-user`). Файлы пользователя в `%USERPROFILE%\OneDrive` никогда не удаляются.
- `lunq-debloater onedrive restore [--report <PATH>] [--reinstall]` — откат сохранённой политики OneDrive и/или запуск `OneDriveSetup.exe` для повторной установки.

### Скриптинг и пайпы в PowerShell

```powershell
# Разбор preflight как PowerShell-объекта
$envInfo = lunq-debloater preflight --format json | ConvertFrom-Json
if ($envInfo.supports_store_removal_policy) { "Политика 26H2 поддерживается!" }

# Поиск самых тяжёлых удаляемых пакетов
lunq-debloater scan --risk removable --localize --sizes --format json |
    ConvertFrom-Json |
    Sort-Object disk_size_bytes -Descending |
    Select-Object -First 10 family_name, disk_size_bytes

# Экспорт, редактирование и проверка своего пресета с защитой Edge
lunq-debloater presets export LUNQTWEAKS .\custom.json
lunq-debloater remove --preset .\custom.json --extra-critical Microsoft.MicrosoftEdge.Stable --dry-run

# Автоматизированное удаление без интерактивных запросов (терминал от имени администратора)
lunq-debloater --format json -q remove --preset LUNQTWEAKS --yes --journal .\run.json > .\result.json
```

### Семантические коды возврата

| Код | Вариант | Значение |
| ---: | :--- | :--- |
| `0` | `Ok` | Команда выполнена успешно |
| `1` | `Error` | Общая ошибка, неверные аргументы или нет совпадений |
| `2` | `PartialFailure` | Завершено, но часть пакетов не удалось удалить/восстановить |
| `3` | `ElevationRequired` | Требуются права администратора |
| `4` | `AllBlocked` | Все выбранные пакеты заблокированы `GuardPolicy` или конфликтом зависимостей |
| `130` | `Cancelled` | Отменено пользователем (`Ctrl+C` или отказ от подтверждения) |

---

## Использование `lunq-debloater-core` как библиотеки

```toml
# Синхронное ядро (без зависимости от tokio)
lunq-debloater-core = { path = "../lunq-debloater-core" }

# С опциональным async-фасадом tokio (для Tauri v2 / async-приложений)
lunq-debloater-core = { path = "../lunq-debloater-core", features = ["tokio"] }
```

### Синхронный пример (`UwpEngine`)

```rust
use std::sync::atomic::AtomicBool;
use lunq_debloater_core::{
    builtin_presets, DefaultGuardPolicy, InUsePolicy, RemovalMode, ScanOptions, UwpEngine,
};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let engine = UwpEngine::new()?;
    let policy = DefaultGuardPolicy::default()
        .with_extra_critical(["Microsoft.MicrosoftEdge.Stable"]);

    let packages = engine.scan(&ScanOptions {
        resolve_localized_names: true,
        resolve_icon_paths: true,
        calculate_disk_size: false,
    }, &policy)?;

    let preset = builtin_presets().into_iter().find(|p| p.id == "LUNQTWEAKS").unwrap();
    let targets = preset.match_packages(&packages);

    let plan = engine.build_plan(
        &packages,
        &targets,
        RemovalMode::Safe,
        InUsePolicy::DeferUntilReboot,
        true,
        &policy,
    )?;

    let cancel = AtomicBool::new(false);
    let report = engine.execute(&plan, |ev| {
        println!("[{:?}] {}% - {}", ev.stage, ev.percent, ev.message);
    }, &cancel)?;

    report.journal.save_to_file(std::path::Path::new("journal.json"))?;
    Ok(())
}
```

### Асинхронный пример (`AsyncUwpEngine`, `tokio`)

```rust
use std::sync::atomic::AtomicBool;
use std::sync::Arc;
use lunq_debloater_core::{AsyncUwpEngine, DefaultGuardPolicy, ScanOptions, UwpEngine};

async fn scan_and_stream() -> Result<(), Box<dyn std::error::Error>> {
    let engine = AsyncUwpEngine::new(UwpEngine::new()?);
    let policy = Arc::new(DefaultGuardPolicy::default());
    let packages = engine.scan(ScanOptions::default(), policy).await?;
    println!("Найдено пакетов: {}", packages.len());

    let _cancel = Arc::new(AtomicBool::new(false));
    Ok(())
}
```

### Подменяемые trait-бэкенды (`BackendSet`)
Для тестов на моках или нестандартной интеграции используйте `UwpEngine::with_backends(BackendSet { ... })`, передав реализации трейтов:  
`PackageBackend`, `DismBackend`, `RegistryBackend`, `PrivilegeProvider`, `ProcessBackend`, `EventLogBackend`, `RestorePointBackend`, `PreflightBackend` и `MetadataBackend`.

---

## Сборка, тестирование и проверка

### Требования
- Rust: `stable-x86_64-pc-windows-msvc`.
- Visual Studio / Build Tools с компонентом **Разработка классических приложений на C++** и Windows 10/11 SDK (`10.0.26100.0`).

### Команды сборки и линтера

В **Developer PowerShell for VS**:
```powershell
cargo fmt --all -- --check
cargo test --workspace --locked
cargo test -p lunq-debloater-core --features tokio --locked
cargo clippy -p lunq-debloater-core --all-targets --features tokio --locked -- -D warnings
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo build --release --locked -p lunq-debloater-cli   # -> target\release\lunq-debloater.exe
cargo run --example scan_demo
```

Из обычного PowerShell / cmd без загруженных переменных среды VS сначала инициализируйте `vcvars64.bat` для установленной версии Visual Studio (например, VS 2022 Community):
```powershell
cmd.exe /c 'call "C:\Program Files\Microsoft Visual Studio\2022\Community\VC\Auxiliary\Build\vcvars64.bat" >nul && cargo test --workspace --locked'
```

### 4 уровня тестирования

1. **Уровень 1 — автоматические тесты на моках (29 тестов на Windows / 30 на Linux, полностью безопасно):**  
   `cargo test --workspace` проверяет `GuardPolicy`, блокировку и топологический порядок `DependencyGraph`, Safe-пайплайн + DISM fallback + retry `0x80073D02`, Expert-пайплайн с гарантированным сбросом `TrustedInstaller` до WinRT, retry `0x80073CFA` + Event Log по `ActivityId`, проверку прав и отмены, JSON-журнал и `Restorer`, `AntiResurrection` (редакции и дедупликацию PFN), инварианты пресетов, парсинг CLI и JSON-вывод, wildcard-поиск, хранилище журналов и exit-коды. Каждый push и Pull Request автоматически проверяется в [GitHub Actions CI](.github/workflows/ci.yml).
2. **Уровень 2 — живые read-only проверки (без прав администратора):**
   ```powershell
   $cli = ".\target\debug\lunq-debloater.exe"
   & $cli preflight
   & $cli scan --risk removable --localize --sizes
   & $cli remove --preset LUNQTWEAKS --dry-run
   & $cli remove *StartMenuExperienceHost* --dry-run   # Ожидаемый код выхода: 4
   & $cli remove *ZuneMusic* --yes                     # Ожидаемый код выхода: 3 (без админа)
   ```
3. **Уровень 3 — удаление и откат одного Store-приложения (терминал от имени администратора):**  
   Выполните `remove *ZuneMusic*`, проверьте `Get-AppxPackage -AllUsers *ZuneMusic*`, затем запустите `restore --list` и `restore --latest`.
4. **Уровень 4 — `Expert`-режим и `Anti-Resurrection` (Windows Sandbox / Hyper-V VM):**  
   Соберите релизный бинарник (`target\release\lunq-debloater.exe`), скопируйте его в **Windows Sandbox** (доступна в Windows 11 Pro+) или **Hyper-V VM со снапшотом** и проверьте `--mode expert --in-use terminate -vv`, отмену по `Ctrl+C` (`exit 130`) и `anti-resurrection apply/revert`.

---

## Дополнительная документация

- [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) — модель потоков (`ComWorker`), трейты `BackendSet`, контракты FFI, схемы реестра и гайд по подключению будущего GUI.
- [docs/TROUBLESHOOTING.md](docs/TROUBLESHOOTING.md) — расшифровка `HRESULT`, поиск событий по `ActivityId`, коды возврата и способы восстановления пакетов.
- [SECURITY.md](SECURITY.md) — модель угроз, границы `TrustedInstaller`, пояснения по антивирусам и порядок сообщения об уязвимостях.
- [CONTRIBUTING.md](CONTRIBUTING.md) — требования к сборке, обязательные проверки, правила мок-тестов и обновления Guard/пресетов.
- [CHANGELOG.md](CHANGELOG.md) — история версий и проверенных билдов Windows 11.
- [AGENTS.md](AGENTS.md) — обязательные инварианты и правила проверки для ИИ-агентов.
- [LICENSE](LICENSE) — текст лицензии MIT.

---

## Лицензия и предупреждение

Проект распространяется под лицензией [MIT](LICENSE).  
Удаление системных и встроенных пакетов в режиме `Expert` может повлиять на работу компонентов Windows. Всегда проверяйте план `--dry-run` перед подтверждением, оставляйте включёнными точки восстановления системы и тестируйте агрессивные сценарии сначала в Windows Sandbox или виртуальной машине.
