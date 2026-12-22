# Voda metodou MLS-MPM

Popis simulace vody v `mpm-core`. Jde o MLS-MPM (Hu et al. 2018, „A Moving Least Squares Material Point Method
with Displacement Discontinuity and Two-Way Rigid Body Coupling“) s přenosem rychlosti APIC (Jiang et al. 2015).

## Přehled

Voda je reprezentována částicemi, které nesou hmotnost a stav (polohu, rychlost, afinní matici rychlosti `C`
a poměr objemu `J`). Pohybové rovnice se řeší na pevné pravoúhlé mřížce se vzdáleností uzlů `dx`. Každý krok
přenese stav částic na mřížku, tam spočítá nové rychlosti a ty přenese zpět na částice. Mřížka mezi kroky
nic nepamatuje.

Jednotky jsou SI, osa y míří nahoru.

## Stav částice

| Veličina | Význam |
|---|---|
| `x_p` | poloha |
| `v_p` | rychlost |
| `C_p` | afinní matice rychlosti (APIC), odhad gradientu rychlosti v okolí částice |
| `J_p` | poměr aktuálního a počátečního objemu, `V_p = V₀ J_p` |

Hmotnost `m` a počáteční objem `V₀` jsou pro všechny částice stejné. Ve scéně se do každé buňky mřížky vloží
2 × 2 částice, takže `V₀ = dx² / 4` a `m = ρ₀ V₀`.

## Stavová rovnice

Voda je slabě stlačitelná. Tlak závisí jen na `J` (Taitova rovnice):

```
p = K (J^(-γ) - 1)
```

Výchozí hodnoty jsou `ρ₀ = 1000 kg/m³`, `γ = 7` a `K` zvolené tak, aby rychlost zvuku `c = sqrt(K γ / ρ₀)`
byla 50 m/s. Skutečná voda má 1480 m/s, ale časový krok je úměrný `dx / c`, takže by simulace byla zhruba
třicetkrát pomalejší. Pro proudění rychlostí do ~5 m/s stačí c desetkrát větší, objem se pak mění nejvýš
o několik procent.

Při `J > 1` je tlak záporný, ale omezený zdola hodnotou `-K`. Voda tedy snese mírný tah, což drží pohromadě
volnou hladinu.

Napětí tekutiny je `σ = -p I` (bez viskozity).

## Váhová funkce

Každá částice ovlivňuje 3 × 3 nejbližších uzlů. Váha je součin jednorozměrných kvadratických B-splinů
`w_ip = N(x) N(y)`, kde pro vzdálenost `d` (v jednotkách `dx`) mezi částicí a uzlem platí:

```
N(d) = 3/4 - d²              pro |d| < 1/2
N(d) = 1/2 (3/2 - |d|)²      pro 1/2 ≤ |d| < 3/2
```

Pro kvadratický B-spline je momentová matice MLS konstantní, `M = dx² / 4 · I`, takže `M⁻¹ = 4 / dx² · I`.

## Jeden krok

### 1. Vymazání mřížky

Hmotnost a hybnost ve všech uzlech se vynuluje.

### 2. P2G (z částic do mřížky)

Pro každou částici a každý z jejích 3 × 3 uzlů:

```
m_i += w_ip m
(m v)_i += w_ip (m v_p + A_p (x_i - x_p))
A_p = m C_p - Δt V₀ J_p σ_p M⁻¹ = m C_p + Δt V₀ J_p p_p · 4 / dx² · I
```

Člen s napětím je síla od tlaku, kterou MLS-MPM přičítá rovnou do hybnosti v uzlu. Tento postup zachovává
hmotnost i hybnost: součet vah je 1 a součet `w_ip (x_i - x_p)` je 0, takže se vnitřní síly v součtu ruší.

### 3. Výpočet na mřížce

V každém uzlu s nenulovou hmotností:

```
v_i = (m v)_i / m_i + Δt g
```

Stěny nádrže tvoří tři vrstvy uzlů u každého okraje mřížky (`WALL_NODES`). Na nich se vynuluje složka rychlosti
mířící do stěny. Tečná složka zůstává (stěna s prokluzem) a složka mířící od stěny také, takže se voda od stěny
může odtrhnout. Vnitřek nádrže začíná v posledním uzlu stěny, tj. ve vzdálenosti `2 dx` od okraje mřížky.

### 4. G2P (z mřížky do částic)

```
v_p = Σ_i w_ip v_i
C_p = 4 / dx² · Σ_i w_ip v_i (x_i - x_p)ᵀ
J_p ← J_p (1 + Δt tr C_p)
x_p ← x_p + Δt v_p
```

Stopa `C_p` je odhad divergence rychlosti, takže `J` sleduje změnu objemu. Částice, která by se dostala
za stěnu, se vrátí na hranici nádrže. Při správném časovém kroku k tomu dochází jen výjimečně.

## Časový krok

Krok musí splňovat podmínku CFL vzhledem k rychlosti zvuku i k rychlosti proudění:

```
Δt ≤ 0,4 dx / (c_max + max |v_p|)
c_max = c · min(1, min J_p)^((1-γ)/2)
```

Rychlost zvuku ve stlačené vodě roste, protože ze stavové rovnice plyne `c² = dp/dρ = K γ / ρ₀ · J^(1-γ)`.
Rozhoduje proto nejstlačenější částice.

Tuto hodnotu vrací `Simulation::max_stable_dt`.

## Scéna „dam break“

Vnitřek nádrže má při každém rozlišení rozměry 4 × 2 m. Na začátku stojí v jejím levém dolním rohu sloupec
vody 1 m široký a 1,2 m vysoký, který se v čase 0 uvolní. Rozlišení se zadává počtem buněk mřížky na šířku
vnitřku nádrže (musí být sudý), na výšku je jich polovina. Uzly stěn jsou navíc.

## Testy

- **Zachování hmotnosti:** po P2G je hmotnost na mřížce rovna hmotnosti částic.
- **Zachování hybnosti:** stlačená kapka ve volném pádu zrychluje jako celek přesně s `g`, přestože uvnitř
  působí velké tlakové síly.
- **Voda v klidu:** vrstva vody s hydrostatickým tlakem zůstane v klidu a hladina se nepohne.
- **Čelo vlny:** poloha čela po protržení hráze se porovná s experimentem Martina a Moyce (1952) pro sloupec
  s poměrem výšky k šířce 2. Simulace je zhruba o 10 % napřed, což je u simulací bez tření a bez zpoždění
  při odstraňování přepážky obvyklé.
- **Stabilita:** během 3 s simulace nevzniknou nekonečné hodnoty, částice neopustí nádrž a průměrný
  poměr objemu se neodchýlí od 1 o víc než 1 %.
