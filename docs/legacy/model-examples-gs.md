# Примеры моделей гибридных систем

> **Source:** `Модели ГС.docx` (2015–2016) + файлы `docs/legacy/examples/`.
> **Status:** actualized 2026-11-30. Блоки «Текущий синтаксис» проверены
> текущим компилятором (`lisma-compiler-cli --validate`); блоки
> «Исторический синтаксис» приведены для справки и текущим компилятором
> не компилируются.
>
> **Важно:** старая форма начальных условий `x(0) = e;` больше не парсится —
> грамматика требует `x(t0) = e;`. Все примеры ниже приведены в текущей форме.
> Канонические актуальные версии части моделей — в `isma-solver/tests/models/`.

## Сводка примеров

| Пример | Текущий код | Статус проверки |
| --- | --- | --- |
| Отскакивающий мячик | `isma-solver/tests/models/ball.lisma` | ✅ validate |
| Седло (предельный цикл) | `isma-solver/tests/models/sedlo.lisma` | ✅ validate |
| Две массы на пружинах | `isma-solver/tests/models/2masses.lisma` | ✅ validate |
| Два бака | `docs/legacy/examples/models-isma-2016/2tanks.txt` | ✅ validate |
| Ван дер Поль | `docs/legacy/examples/models-isma-2016/2equations.txt` (с `t0`) | ✅ validate |
| Асинхронный генератор (ЭЭС) | `docs/legacy/examples/models-isma-2016/redplot.txt` | ✅ validate |
| Stick-slip (трение) | `docs/legacy/examples/models-isma-2016/stickSlip2.txt` | ✅ validate |
| Шасси | `docs/legacy/examples/models-isma-2016/shassi.txt` | ✅ validate |
| Тесты Новикова (жёсткие ОДУ) | `docs/legacy/examples/models-isma-2016/Novikov_tests/` (нужен `t0`) | ⚠️ с поправкой `t0` |

---

## 1. Отскакивающий мячик

Мяч падает под действием силы тяжести, при контакте с поверхностью скорость
меняет знак. Два состояния: взлёт (`vzlet`) и падение (`padenie`).

### Текущий синтаксис

```lisma
const g = 9.81;

v' = -g;
y' = v;
y(t0) = 10;

state vzlet (y<0) {
  v' = -g;
  y' = v;
  set v = -v;
} from init, padenie;

state padenie (v<0) {
  v' = -g;
  y' = v;
} from init, vzlet;
```

### Исторический синтаксис LISMA 2007

```lisma
y=10;
v'=-g;
y'=v;
vzlet [y<0] is
v'=-g;
y'=v;
v=-v;
from;
padenie [v<0] is
v'=-g;
y'=v;
from;
const g =9.81;
v' = -g;
y' = v;
y (0) = 10;
```

Отличия: блок состояния `name [guard] is ... from ...` заменён на
`state name (guard) { ... } from ...;`; мгновенная смена значения — через `set`;
начальное условие — `y(t0) = 10;`.

---

## 2. Седло (предельный цикл)

Система `x1' = L1*x1`, `x2' = L2*x2` с четырьмя состояниями, меняющими знаки
координат при пересечении границ — предельный цикл вокруг седла.

### Текущий синтаксис

```lisma
const L1 = 1.725;
const L2 = -1.725;

x1' = L1*x1;
x2' = L2*x2;

x1(t0) = 0.001;
x2(t0) = 1;

state st1 (x1<1 && x2<0.0011) {
  set x1 = 0.001;
  set x2 = 1;
} from init, st4;

state st2 (x1>1 && x2<0.001) {
  set x1 = -0.001;
  set x2 = -1;
} from st1;

state st3 (x1<-1 && x2>-0.001) {
  set x1 = 0.001;
  set x2 = -1;
} from st2;

state st4 (x1>1 && x2>-0.001) {
  set x1 = -0.001;
  set x2 = 1;
} from st3;
```

### Исторический синтаксис LISMA 2007

```lisma
L1=1.725;
L2=-1.725;
x1=0.001;
x2=1;
x1'=L1*x1;
x2'=L2*x2;
st1 [(x1<1) and (x2<0.001 1)] is
x1=0.001;
x2=1;
from init, st4;
st2 [(x1>1) and (x2<0.001)] is
x1=-0.001;
x2=-1;
from st1;
...
```

---

## 3. Два бака

Классическая тестовая модель (университет Дортмунда): два сообщающихся бака с
клапанами. Входной клапан открывается мгновенно в t=0, клапан V12 — в
`TIME1 = 60` с, выходной — в `TIME2 = 85` с. Контроллер держит уровень второго
бака в коридоре `[L_minus, L_plus]`. Инерция клапанов моделируется блоками
событийного управления (`if`).

### Текущий синтаксис

```lisma
const H = 0.39;
const d1 = 0.12;
const d2 = 0.05;
const TIME1 = 60;
const TIME2 = 85;

const L_plus = 0.9;
const L_minus = 0.3;

VInput = 1.11111E-4;

p1'=0; p2'=0;
p1(t0)= 80; p2(t0)= 80;

S1 = pi*pow(d1, 2)/4;
S2 = pi*pow(d2, 2)/4;
K1 = 0.000185*exp(-0.000006*pow(p1, 3))*L1;
K2 = 0.000226*exp(-0.0000057*pow(p2, 3))*L2;
V12 = K1*sqrt(h1-(h2-H)*B);
Vout = K2*sqrt(h2);
B = 0;
L1 = 0;
L2 = 0;

h1'= (VInput - V12)/S1;
h2'= (V12 - Vout)/S2;
TIME'=1;
st = 0;

if (h2 >  H) { B = 1; }
if (h2 <= H) { B = 0; }
if (p1 <  80) { L1 = 1; }
if (p1 >= 80) { L1 = 0; }
if (p2 <  80) { L2 = 1; }
if (p2 >= 80) { L2 = 0; }

if (p1 < 0) {set p1=0.00001; p1'=0;}
if (p2 < 0) {set p2=0.00001; p2'=0;}

state V12closed (TIME > 0) {
  p1'= 0;
  st = 1;
} from init;

state V12open (TIME > TIME1) {
  p1'= -1;
  st = 2;
} from V12closed;

state VoutOpen (TIME > TIME2) {
  p1'= -1;
  p2'= -1;
  st = 3;
} from V12open;

state full (h2 >= L_plus) {
  p1'= -1;
  p2'= -1;
  st = 4;
} from VoutOpen, empty;

state empty (h2 <= L_minus) {
  p1'= -1;
  p2'= 1;
  st = 5;
} from full;
```

Здесь `pi` — встроенная константа (не требует объявления), `TIME` — внутренняя
переменная времени (компилятор добавляет `TIME' = 1` автоматически; в модели
она переопределена явно).

### Исторический синтаксис LISMA 2007

```lisma
H=0.39;
d1=0.12; d2=0.05;
TIME1=60; TIME2=85;
Lplus=0.9; Lminus=0.3;
VInput=1.11111E-4;
p1=80; p2=80;
macro S1 = Pi*d1*d1/4;
macro S2 = Pi*d2*d2/4;
macro K1 = 0.000185*exp(-0.000006 *pow(p1, 3))*L1;
macro K2 = 0.000226*exp(-0.0000057*pow(p2, 3))*L2;
macro V12 = K1*sqrt(h1-(h2-H)*B);
macro Vout= K2*sqrt(h2);
h1'=(VInput - V12)/S1;
h2'=(V12 - Vout)/S2;
p1~=max(0, min(p1, 80));
p2~=max(0, min(p2, 80));
if (h2>H) then B~=1; endif;
if (h2<=H) then B~=0; endif;
...
V12closed [TIME>0] is
p1'=0;
from init;
...
```

Отличия: `macro X = ...` (макросы без `#`) заменены на обычные алгебраические
уравнения; оператор `~=` (алгебраическое уравнение) заменён на `=`;
`if ... then ... endif;` заменён на `if (...) { ... }`.

---

## 4. Две массы на пружинах

Два груза на пружинах, закреплённых к стене. При сближении массы «склеиваются»
(сохранение импульса), пока сила натяжения их не разводит. Состояния:
`separate` и `together`.

### Текущий синтаксис

```lisma
const k1 = n1 = m1 = m2 =1;
const k2 = n2  = 2;

x1 '= 0;
x2 '= 0;
v1 '= 0;
v2 '= 0;
a1 = 0;
a2 = 0;
st '= 0;

x1 (t0) = 0;
x2 (t0) = 3;

state separate (st<abs(k1*n1-k2*n2-x1*(k1-k2))) {
  x1'=v1;
  v1'=k1*(n1-x1)/m1;
  x2'=v2;
  v2'=k2*(n2-x2)/m2;

  set st = 10;
  a1 = k1*(n1-x1)/m1;
  a2 = k2*(n2-x2)/m2;
  st '= 0;

} from init, together;

state together( x1>=x2 && v1>=v2 ) {
  set st = 10;
  set v1 = (m1*v1+m2*v2)/(m1+m2);
  set v2 = v1;

  v1' = (k1*n1+k2*n2-x1*(k1+k2))/(m1+m2);
  v2' = (k1*n1+k2*n2-x2*(k1+k2))/(m1+m2);
  x1' = v1;
  x2' = v2;

  a1 = (k1*n1+k2*n2-x1*(k1+k2))/(m1+m2);
  a2 = (k1*n1+k2*n2-x2*(k1+k2))/(m1+m2);
  st'=-st;
} from init, separate;
```

Демонстрирует: цепочки констант (`const k1 = n1 = m1 = m2 = 1;`), алгебраические
уравнения внутри состояний, `set`-прыжки при столкновении.

---

## 5. Ван дер Поль

Жёсткая система, описывающая осцилляции (электронные генераторы, сердце):

```lisma
y1'=y2;
y2'=100.0*(1.0-y1*y1)*y2-y1;

y1 (t0)=2.0;
y2 (t0)=0.0;
```

---

## 6. Асинхронный генератор (ЭЭС)

Модель асинхронного генератора в координатах Парка (потокосцепления статора
и ротора, частота ротора, скольжение, токи):

```lisma
const pi = 3.1415;

const Rs1 = 0.4753;
const Rs2 = 0.4623;
const Rr3 = 0.2970;
const Rr2 = 0.293;
const tj = 26.87;
const a2 = 6.5109;
const Mc = 0;

const w1 = 1.0;
const Lr = 3.496;
const Ls = 3.456;
const Lu = 3.4;

// equations
t '=1;

Fsx' = 1.0 - Rs1 * Fsx + Rs2 * Frx + Fsy;
Fsy' = -Rs1 * Fsy + Rs2 * Fry - Fsx;
Frx' = (1.0 - wp) * Fry - Rr3 * Frx + Rr2 * Fsx;
Fry' = -(1.0 - wp)* Frx - Rr3 * Fry + Rr2 * Fsy;
wp' = (1.0)/tj * (a2 * (Fsy*Frx - Fsx*Fry) - Mc);

s = (w1-wp)/w1;
d = (1.0)/(Lr*Ls - Lu*Lu);

Isx = d * (Fsx*Lr - Frx*Lu);
Isy = d * (Fsy*Lr - Fry*Lu);
Irx = d * (Frx*Ls - Fsx*Lu);
Iry = d * (Fry*Ls - Fsy*Lu);

Is = Isx * sin(w1*t + pi/2) - Isy * sin(w1*t);
Ir = Irx * sin(s*w1*t + pi/2) - Iry * sin(s*w1*t);
```

Здесь `t` — пользовательская переменная времени (`t' = 1`), а не внутренняя `TIME`.

### Шестимашинная ЭЭС

Полная модель шестимашинной электроэнергетической системы (тестовая схема
«Энергосетьпроект») содержит 279 нелинейных алгебро-дифференциальных уравнений
и записывается компактно благодаря циклам и индексной форме:

```lisma
const Rs1 = 0.4753, Rs2 = 0.4623;
for i = 1:6 {
  Fsx[i]' = 1.0 - Rs1*Fsx[i] + Rs2*Frx[i] + Fsy[i];
  Fsy[i]' = -Rs1*Fsy[i] + Rs2*Fry[i] - Fsx[i];
  Frx[i]' = 0;
  Fry[i]' = 0;
}
```

Без индексной формы модель состояла бы из десятков повторяющихся уравнений.
См. раздел «Циклы и индексная форма» в [user-manual.md](user-manual.md).

---

## 7. Stick-slip (сухое трение)

Тело на ленте: стик-слип динамика с тремя состояниями (прилипание, скольжение
со сухим трением, скольжение с амортизацией):

```lisma
const m = 1; // Масса тела
const k = 2;
const Vp = 2;
const Fs = 5.88;
const Fc = 2.94;
const Ktr = 0.6;

x'= 0;
V'= 0;
z = 0;

state stick (V <= 0) {
    x' = Vp;
    z = 0;

    V' = 0;
    set V = 0;
} from init, slip_shtrib, slip_amolton;

state slip_shtrib (((k * x >= Ktr * m * g) && z != 2) || ((V>0) && (V <= 1))) {
    x'= Vp - V;
    V'= (k * x - (Fs - Fc * V)) / m;
    z = 1;
} from stick, slip_amolton;

state slip_amolton ((k * x >= Ktr * m * g) && (V > 1)) {
    x' = Vp - V;
    V' = (k * x - Fc) / m;
    z = 2;
} from slip_shtrib;
```

Здесь `g` — встроенная константа (9.80665), не требует объявления.

---

## 8. Шасси

Модель динамики шасси (20+ констант, 5 состояний). Единственный пример из
дистрибутива 2016, уже использующий текущую форму `TIME(t0)=0;`:
`docs/legacy/examples/models-isma-2016/shassi.txt`.

---

## 9. Тесты Новикова

31 тестовых файлов классических жёстких систем ОДУ (точность, жёсткость) —
`docs/legacy/examples/models-isma-2016/Novikov_tests/Ex1.txt … Ex25.txt`,
`2Ex1.txt … 2Ex6.txt`. Файлы используют старую форму `y(0) = 1;` — все 31
файл проверяется текущим компилятором после замены `(0)` на `(t0)`. Пример (Ex1):

```lisma
// t_k = 1.0
// h_0 = 0.01
// y(t) = exp(-100t)

y'=-100*y;
y (t0)=1.0;
```

Актуальные версии части тестов — `isma-solver/tests/models/Ex1.lisma`,
`Ex2.lisma`, `Ex3.lisma`.

---

## Графический редактор (statechart)

Файл `docs/legacy/examples/models-isma-2016/next/TwoTanks_final.iscm2` — JSON-
модель визуального редактора состояний: каждый узел (main/init/states) содержит
фрагмент LISMA-текста. Текущий редактор (blueprint editor, `*.scisma`) описан в
`rust/isma-ui/docs/javafx-reference/blueprint-editor/`.
