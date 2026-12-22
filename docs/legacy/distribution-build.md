# Сборка дистрибутива

> **Source:** `Сборка дистрибутива.docx` (2015–2016, Maven + MPJ).
> **Status:** rewritten for the current Gradle-based build (actualized 2026-11-30).
> The original described a Maven build with the MPJ (Meta Programming Java) framework
> and the `isma-distrib` assembly module. All of that is gone: the project is now
> Gradle (Kotlin DSL) + JPMS, and the distribution is produced by `.ci-cd/build-bundle.sh`.

## Требования

- **JDK 26** (все модули компилируются с `sourceCompatibility = "26"` / `targetCompatibility = "26"`,
  см. корневой `build.gradle.kts`);
- **Git** с поддержкой подмодулей;
- Gradle-обёртка `./gradlew` (версия Gradle фиксируется в `gradle/wrapper/`).

Версии всех зависимостей и плагинов централизованы в `gradle/libs.versions.toml`
(алиасы `libs.*`). Версия самого проекта — `1.0.0` (корневой `build.gradle.kts`, `group = "ru.nstu.isma"`).

## Структура проекта

```
isma/
├── lisma-compiler/          # компилятор LISMA → HSM → .class
│   ├── hsm-core/            # внутреннее представление модели (см. hsm-internal-representation.md)
│   ├── hsm-fdm/             # аппроксимация ДУЧП методом конечных разностей
│   ├── lisma-translator-hsm/# транслятор LISMA → HSM (ANTLR4)
│   ├── hsm-jvm/             # генерация и компиляция класса расчётной модели
│   ├── hsm-jvm-calcmodel/   # рантайм-модель (HybridSystem, DaeSystem, ...)
│   ├── lib/                 # публичный API: LismaCompiler
│   ├── runtime/             # публичный API: LismaModelRuntime
│   ├── cli/                 # CLI-компилятор (lisma-compiler-cli)
│   └── lisma-lsp/           # языковой сервер (LSP over stdio)
├── isma-solver/             # численные методы и CLI-раннер (simulation-runner-cli)
├── isma-jvm-lib/exchange-format/  # бинарный формат результата
├── isma-ui/                 # подмодуль git: JavaFX-приложение (отдельный Gradle-проект)
├── grin/                    # подмодуль git: просмотр графиков (отдельный Gradle-проект)
└── .ci-cd/build-bundle.sh   # сборка дистрибутива
```

`isma-ui` и `grin` — **git-подмодули**, standalone Gradle-проекты; они не входят в
`settings.gradle.kts` корневого репозитория и собираются своими `./gradlew`.

## Сборка

### 1. Инициализация подмодулей

```bash
git submodule update --init --recursive
```

### 2. Проверочная сборка всех модулей

```bash
./gradlew build
```

### 3. Сборка дистрибутива

```bash
./.ci-cd/build-bundle.sh
```

Скрипт (`.ci-cd/build-bundle.sh`) делает следующее:

1. При отсутствии `isma-ui/settings.gradle.kts` или `grin/settings.gradle.kts`
   выполняет `git submodule update --init --recursive`.
2. Собирает пять дистрибутивов приложений через `installDist`:

   | Приложение | Задача Gradle | Исходный путь |
   | --- | --- | --- |
   | ISMA UI | `:isma-ui:app:installDist` (в подмодуле) | `isma-ui/isma-ui/app/build/install/app` |
   | Grin | `:grin:gui:app:installDist` (в подмодуле) | `grin/grin/gui/app/build/install/app` |
   | LSP | `:lisma-compiler:lisma-lsp:installDist` | `lisma-compiler/lisma-lsp/build/install/isma-lsp` |
   | Компилятор | `:lisma-compiler:cli:installDist` | `lisma-compiler/cli/build/install/lisma-compiler-cli` |
   | Раннер | `:isma-solver:cli:installDist` | `isma-solver/cli/build/install/simulation-runner-cli` |

3. Копирует их в `build/bundle/` с именами:
   `isma-ui-app`, `grin-app`, `isma-lsp-app`, `lisma-compiler-cli-app`, `simulation-runner-cli-app`.
4. Генерирует и помечает исполняемым скрипт `build/bundle/run-ui.sh`.

Каталог `build/bundle/` очищается и создаётся заново при каждом запуске.

## Запуск

```bash
build/bundle/run-ui.sh
```

`run-ui.sh` запускает UI с переменными окружения, указывающими на все инструменты:

```bash
exec env \
  "ISMA_GRIN_SCRIPT=$SCRIPT_DIR/grin-app/bin/app" \
  "ISMA_LSP_SCRIPT=$SCRIPT_DIR/isma-lsp-app/bin/isma-lsp" \
  "ISMA_COMPILER_CLI=$SCRIPT_DIR/lisma-compiler-cli-app/bin/lisma-compiler-cli" \
  "ISMA_RUNNER_CLI=$SCRIPT_DIR/simulation-runner-cli-app/bin/simulation-runner-cli" \
  "$SCRIPT_DIR/isma-ui-app/bin/app"
```

Для каждого инструмента UI разрешает путь в порядке:

1. переменная окружения (`ISMA_COMPILER_CLI`, `ISMA_RUNNER_CLI`, `ISMA_GRIN_SCRIPT`, `ISMA_LSP_SCRIPT`);
2. системное свойство JVM (`isma.compiler.cli`, `isma.runner.cli`, `isma.grin.script`, `isma.lsp.script`);
3. иначе — `IllegalStateException`.

### Запуск из IDE (IntelliJ IDEA)

В конфигурации запуска укажите VM options:

```
--enable-native-access=javafx.graphics
-Disma.compiler.cli=/path/to/lisma-compiler-cli-app/bin/lisma-compiler-cli
-Disma.runner.cli=/path/to/simulation-runner-cli-app/bin/simulation-runner-cli
-Disma.grin.script=/path/to/grin-app/bin/app
-Disma.lsp.script=/path/to/isma-lsp-app/bin/isma-lsp
```

Через Gradle: `./gradlew :isma-ui:app:run` — свойства настраиваются автоматически
(на `$rootDir/build/bundle/`, поэтому сначала выполните `build-bundle.sh`).

## Архитектура «UI + отдельные процессы»

UI не содержит компилятора и численных методов. Он запускает инструменты как
отдельные процессы и общается с ними через stdio:

```mermaid
flowchart LR
    UI["isma-ui (JavaFX)"]
    COMP["lisma-compiler-cli\n(LISMA → .class)"]
    RUN["simulation-runner-cli\n(.class → результат)"]
    LSP["isma-lsp\n(LSP over stdio)"]
    GRIN["grin-app\n(графики)"]
    UI -- "stdin: исходник LISMA\nstdout: .class / диагностика" --> COMP
    UI -- "аргументы: модель, метод, параметры\nstdout: бинарные строки результата" --> RUN
    UI -- "semantic tokens" --> LSP
    UI -- "файл результата" --> GRIN
```

Протоколы:

- **Компилятор:** LISMA на stdin; на stdout — байты `.class` (режим по умолчанию)
  или диагностика `row:col:message` (`--validate`); ненулевой код возврата при ошибках.
- **Раннер:** `--model <path> --start --end --step --method ...`; на stdout —
  бинарный формат обмена (строка на шаг интегрирования); `--list-methods` — список методов.
- **LSP:** JSON-RPC 2.0 с фреймингом `Content-Length` (см. `docs/isma-lsp/`).

Подробности интеграции — в `rust/isma-ui/docs/javafx-reference/03-external-services.md`.

## Версионирование

- Версия проекта: корневой `build.gradle.kts` (`version = "1.0.0"`).
- Версии зависимостей: `gradle/libs.versions.toml` — единственный источник;
  дублирование `group`/`version`/`repositories` запрещено.
- Обновление версий зависимостей — через плагин `ben-manes-versions`.
