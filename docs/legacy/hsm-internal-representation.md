# Внутреннее представление модели гибридной системы (HSM)

> **Source:** `Внутреннее представление модели гибридной системы (HSM).doc` (2015–2016).
> **Status:** actualized 2026-11-30 against the Kotlin `hsm-core` module;
> **2026-12: Kotlin-модули компилятора (`hsm-core`, `hsm-fdm`,
> `lisma-translator-hsm`, `hsm-jvm`, `lib`) удалены** — представление портировано
> в Rust-воркспейс `rust/lisma/` (крейты `lisma-hsm`, `lisma-translator`,
> `lisma-fdm`, `lisma-backend-jvm`), поведение сохранено (дифференциальные
> тесты на всём корпусе `e2e-tests/models/`). Нижеописанные Kotlin-классы —
> справочная модель данных; их Rust-эквиваленты несут те же имена сущностей
> (HSM, HMVariable-таблица, выражения INFIX/POLIZ, автомат ГС).
> Публичный интерфейс компиляции теперь — CLI-контракт `lisma-compiler-cli`
> (LISMA на stdin, `.class` на stdout), см. AGENTS.md, раздел
> «Rust toolchain».

## Назначение

HSM — универсальное внутреннее представление (УВП) модели гибридной системы.
Транслятор LISMA (`lisma-translator-hsm`) строит `HSM` из исходного текста;
конвейер компиляции затем преобразует его в исполняемый класс расчётной модели:

```mermaid
flowchart LR
    SRC["LISMA source"] --> TR["lisma-translator\n(Rust)"]
    TR --> HSM["HSM (lisma-hsm)"]
    HSM --> FDM["lisma-fdm\n(только если isPDE)"]
    FDM --> HSM2["HSM (аппроксимированный)"]
    HSM2 --> JVM["lisma-backend-jvm\n(HSM → Java source → javac)"]
    JVM --> CLS["self-contained .class\n(equations, transitions, initial conditions\nas generated Java code)"]
    CLS --> RT["LismaModelRuntime.load\n(fresh classloader)"]
```

Публичные API: CLI `lisma-compiler-cli` (`rust/lisma/crates/lisma-compiler-cli`:
compile/validate, LISMA на stdin, `.class` на stdout) и
`LismaModelRuntime.load` (`lisma-compiler/runtime` — JVM, без изменений).

## Корневой объект

```java
public final class HSM implements IHSM {
    private HMVariableTable variables;   // таблица переменных (глобальное состояние)
    private HMStateAutomata automata;    // автомат ГС (создаётся с init-состоянием "init")
    private HMLinearSystem linearSystem; // система линейных алгебраических уравнений
    private List<String> out;            // имена переменных для вывода

    public boolean isPDE();              // есть ли в таблице ДУЧП
    public HSM initTimeEquation(double start); // добавляет ODE TIME' = 1, если нет
}
```

`IHSM` — маркерный интерфейс (`extends Serializable`). `HSM` — только
представление уровня компиляции; в артефакте `.class` его нет — все данные
модели (уравнения, переходы, начальные условия) генерируются как Java-код.

## Таблица переменных

`HMVariableTable` — `Map<String, HMVariable>` с **поиском по цепочке родителей**:
таблица состояния ссылается на глобальную таблицу модели, и переменная, объявленная
в состоянии, переопределяет глобальную с тем же именем (в рамках этого состояния).
Таблица также хранит `setters` (`Map<String, HMExpression>`) — мгновенные действия.

Иерархия переменных (пакет `var/`):

```mermaid
classDiagram
    class HMVariable { +String code }
    class HMEquation { +HMExpression rightPart }
    class HMDerivativeEquation { +HMConst initial }
    class HMAlgebraicEquation
    class HMPartialDerivativeEquation { +List~HMBoundaryCondition~ boundaries }
    class HMConst { +Double value }
    class HMUnnamedConst
    class HMAtom
    HMVariable <|-- HMEquation
    HMEquation <|-- HMDerivativeEquation
    HMDerivativeEquation <|-- HMPartialDerivativeEquation
    HMEquation <|-- HMAlgebraicEquation
    HMEquation <|-- HMConst
    HMConst <|-- HMUnnamedConst
    HMVariable <|-- HMAtom
```

Константы — разновидность уравнений (`HMConst extends HMEquation`): их
значение задаётся выражением, вычисляемым на этапе семантического анализа.
`HMAtom` — наследие (`cond/`): атом `left`/`right`/`op`.

| Класс | Назначение |
| --- | --- |
| `HMEquation` | уравнение: переменная + правая часть (`HMExpression`) |
| `HMDerivativeEquation` | ОДУ: хранит начальное условие как `HMConst` (по умолчанию 0) |
| `HMAlgebraicEquation` | алгебраическое уравнение (без начального условия) |
| `HMPartialDerivativeEquation` | ДУЧП: границы, пространственные переменные → порядок производной, параметры |
| `HMConst` | константа; `isCalulated()` = значение вычислено (`ConstValueCalculator`) |
| `HMUnnamedConst` | безымянная константа — обёртка числовых литералов (`unnamed_const@<uuid>`) |

## ДУЧП (пакет `var/pde/`)

| Класс | Назначение |
| --- | --- |
| `HMSpatialVariable` | пространственная переменная: `valFrom`/`valTo` (границы области, `HMConst`) |
| `HMSampledSpatialVariable` | дискретизация: `ApproximateType` (`BY_STEP` / `BY_NUMBER_OF_PIECES`) + `apxVal`; `getStepSize()`, `getPointsCount()` |
| `HMBoundaryCondition` | краевое условие: `equation`, `derOrder`, `atApxVar`, `side` (`LEFT`/`RIGHT`/`BOTH`), `value` (выражение), `type` (`DIRICHLET`/`NEUMANN`) |

Все дополнительные данные ДУЧП используются FDM-конвертером (`rust/lisma/crates/lisma-fdm`) для
аппроксимации краевой задачи методом конечных разностей до системы ОДУ.

## Выражения (пакет `exp/`)

`HMExpression` — последовательность токенов `EXPToken` с типом представления
`INFIX` или `POLIZ`. Для хранения и вычислений используется обратная польская
запись; инфиксная форма восстанавливается для отображения
(`Poliz2InfixConverter` / `Infix2PolizConverter` в `service/`).

```mermaid
classDiagram
    class HMExpression { +Type type }
    class EXPToken
    class EXPOperand { +HMVariable variable }
    class EXPOperator { +Code code +Type type +ArityType arity +int priority }
    class EXPFunctionOperand { +String name +List~HMExpression~ args }
    class EXPMathFunction
    class EXPPDEOperand { +Order order }
    class EXPParenthesis
    class HMCondition
    EXPToken <|-- EXPOperand
    EXPToken <|-- EXPOperator
    EXPToken <|-- EXPParenthesis
    EXPOperand <|-- EXPPDEOperand
    EXPOperand <|-- EXPFunctionOperand
    EXPFunctionOperand <|-- EXPMathFunction
    HMExpression *-- EXPToken
    HMExpression <|-- HMCondition
```

- `EXPOperand` — ссылка на переменную модели.
- `EXPPDEOperand` — частная производная: переменная + пространственная переменная
  (+ вторая для смешанных производных) + `Order` (`ONE`…`FIVE`).
- `EXPFunctionOperand` — вызов именованной функции; `EXPMathFunction` — функция,
  связанная с `HMVariable` (пользовательские функции).
- `HMCondition` — подкласс `HMExpression`, отмечающий предикат перехода
  (допускаются логические операторы и сравнения). `HMAtom` (`cond/`) —
  наследие: атом `left`/`right`/`op`.

### Операторы и приоритеты

`EXPOperator`: `Code` (ADD, SUB, MUL, DIV, INVOLUTION, GT, LT, GE, LE, EQUAL,
NOT_EQUAL, AND, OR, NOT), `Type` (ALGEBRAIC / COMPARE / LOGICAL),
`ArityType` (UNARY / BINARY / TRINAR). Приоритет: **больше = сильнее связывает**.

| Приоритет | Операторы |
| --- | --- |
| 92 / 91 | унарные `+` / `-` |
| 90 | `not` (`!`) |
| 80 | `*` `/` |
| 70 | `+` `-` |
| 60 | `<` `<=` |
| 50 | `>` `>=` |
| 40 | `==` |
| 30 | `!=` |
| 20 | `and` (`&&`) |
| 10 | `or` (`\|\|`) |

## Автомат ГС (пакет `hybrid/`)

| Класс | Назначение |
| --- | --- |
| `HMStateAutomata` | `LinkedHashMap<String, HMState> states`, `LinkedHashSet<HMTransaction> transactions`, `LinkedHashSet<HMPseudoState> pseudoStates`, init-состояние; `addTransaction(from, to, condition)`, `getAllFrom/getAllTo(state)` |
| `HMState` | состояние: `code` + собственная `HMVariableTable` (переопределяет глобальные переменные); при добавлении таблица состояния привязывается к таблице модели как родитель |
| `HMPseudoState` | условный блок событийного управления: UUID-код + `HMExpression condition` |
| `HMTransaction` | переход: `source`, `target`, `HMExpression condition`; равенство по паре (source, target) |

## СЛАУ (пакет `linear/`)

`HMLinearSystem` (переменные `Map<String, HMLinearVar>`, также инжектятся в таблицу
модели), `HMLinearVar` (индекс столбца), `HMLinearEquation` (левая часть —
`ArrayList<HMExpression>` по столбцам + правая часть), `LinearSystemMatrix`,
`LinearEquationsSolver`, `HMLinearAlg`, `utils/MatrixPrint.kt`.

## Событийные функции (пакет `events/`)

`HSMEventFunctionGroup` — список `HMExpression` + необязательный `EXPOperator.Code`
(AND/OR) для соединения событийных функций; `HSMEventFunctionGroupEvaluator` —
оценка группы.

## Сервисы (пакет `service/`)

| Класс | Назначение |
| --- | --- |
| `ConstValueCalculator` | вычисление значений констант (с проверкой выражений) |
| `Infix2PolizConverter` / `Poliz2InfixConverter` | преобразования формы записи выражений |
| `PDEInitialValueCalculator` | вычисление начальных значений ДУЧП на сетке |
| `HSM2TextDumpTranslator` | текстовый дамп модели (отладка) |

`common/HMExpressionBuilder` рендерит `HMExpression` в Java-исходный код для
генерации расчётной модели (`abs/sin/cos/tg/exp/sqrt/pow/max/min/sign` → `Math.*`,
`and/or` → `&&/\|\|`); `IndexProvider` — интерфейс доступа к индексам массивов
дифференциальных/алгебраических уравнений.

## Ошибки (Kotlin, `models/`)

```kotlin
sealed interface IsmaError
data class IsmaSyntaxError(val row: Int, val col: Int, val message: String)
data class IsmaSemanticError(val message: String)
class IsmaErrorList
```

## Отличия от представления 2015 года

| Было в 2015 | Стало сейчас |
| --- | --- |
| `HMImput` (входные переменные) | **удалён** — входные значения задаются начальными условиями |
| `HMFunction` | **удалён** — функции описываются `EXPFunctionOperand`/`EXPMathFunction` в выражениях |
| `HMApproximateVariable` | `HMSpatialVariable` + `HMSampledSpatialVariable` |
| `HMPDEBound` | `HMBoundaryCondition` |
| `HMPartialDerEquation` | `HMPartialDerivativeEquation` |
| — | добавлены: `HMPseudoState`, `HSMEventFunctionGroup(Evaluator)`, `HMLinearSystem` + `linear/*`, `EXPMathFunction`, `EXPFunctionOperand`, `HMUnnamedConst`, `HSM.out` |
