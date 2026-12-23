# geezer — custom goose TUI « Claude Code × SuperSeedr »

Proof of concept d'une UI terminal pour goose : le côté épuré et inline de Claude Code
(transcript qui défile, input en bas) + le côté spectaculaire de SuperSeedr
(panneaux bordés, gauges, sparklines, thème gruvbox, animations).

100 % ratatui 0.30 + crossterm 0.29 (mêmes versions que SuperSeedr), un seul binaire Rust.

## Fonctionnalités (POC)

- hélice d'ADN animée en braille dans la sidebar (vitesse ∝ tok/s)
- cartouche modèle : effort ▰▰▰▰▱, thinking tokens, provider
- contexte (gauge + %), git réel (branche, dirty, ±fichiers, +/−, commit), mode d'approbation

![preview](preview.png)

## Lancer

```bash
cd ~/Projects/geezer
cargo run --release                 # TUI live (30 fps, interactif)
./target/release/geezer --help
```

Option visuelle : `--style mix|blocks|braille|stipple|density` — défaut **mix** :
sparklines/charts en **braille** (petits points) + gauges et barres de chargement
(tools dans le chat, contexte, effort) en **densité** (points pleins).

Raccourcis : taper un message + `Entrée` (réponse simulée), `PgUp`/`PgDn` pour scroller
(ça décroche le « suivi », `End` pour recoller en bas), `Ctrl+C` pour quitter.

## Captures headless (sans terminal)

```bash
./target/release/geezer --snapshot out/snap.svg --tick 90
rsvg-convert -w 1500 out/snap.svg -o out/snap.png
# --tick avance la simulation dans le temps (animation, streaming, tool en cours…)
# --cols / --rows pour changer la taille (défaut 140x42)
```

Captures déjà générées : `out/snap.png` (tool en cours + streaming) et
`out/snap2.png` (tool terminé + 2e tour).

## Layout

```
┌ sidebar (30) ─┬ transcript (flex) ────────────┬ header box ────────┐
│ session       │ messages user/assistant       │ logo GOOSE animé   │
│ modèle        │ markdown léger + code inline  │ modèle · provider  │
│ contexte [██] │ boîtes d'outils encadrées     │ statut + tok/s     │
│ stats / coût  │ (✓ terminé, ⠋ en cours + barre│ sparkline          │
│ extensions    │   de progression)             ├────────────────────┤
│ todo          │ auto-scroll « suivi »         │ activité (log)     │
│               │                               ├────────────────────┤
│               │                               │ débit tok/s        │
├───────────────┴───────────────────────────────┴────────────────────┤
│ ✎ MESSAGE  ❯ …curseur…                         popup /commandes    │
╰─────────────────────────────────────────────────────────────────────╯
 footer : version + session/provider/modèle
```

## Animations

- logo **GOOSE** en blocs 3 lignes avec gradient animé (échelle du thème)
- bordure du header qui pulse (`pulse(aqua, yellow)`, période 48 ticks)
- spinner braille sur les tools en cours + statut « réflexion… » qui pulse
- barre de progression + chrono du tool en cours (ratio temps / ETA)
- curseur de streaming clignotant en fin de texte
- sparkline de débit (historique) dans le header + panneau DÉBIT
- horloge de session dans le journal d'activité

## Thème : 100 % ANSI, suit le thème du terminal

Aucune couleur RGB en dur dans `src/theme.rs` : uniquement `Color::Reset`
(fond + texte par défaut du terminal) et `Color::Indexed(0..=15)` (palette ANSI
remappée par le terminal). Mapping identique à celui qu'Omarchy génère dans
`kitty.conf` : `0 = background`, `1 red`, `2 green`, `3 yellow`, `4 blue`,
`5 magenta`, `6 cyan`, `7 foreground`, `8 muted`, `9..15 = bright_*`.
Quand tu changes de thème Omarchy (`omarchy-theme-set …`), toute l'UI suit
automatiquement : fond, texte, accents, bordures, hélice, charts.

Les animations sont quantifiées sur la palette (pas de lerp RGB possible en
ANSI) : `theme::cycle(&[a, b], tick, period)` et `Theme::rainbow(tick, period)`
cyclent dans l'échelle de couleurs du terminal.

### Snapshots et thème

L'export SVG résout les couleurs ANSI avec le `colors.toml` du thème Omarchy :

```bash
./target/release/geezer --snapshot out/x.svg --tick 90            # thème courant
./target/release/geezer --snapshot out/x.svg --tick 90 --palette gruvbox
./target/release/geezer --snapshot out/x.svg --tick 90 --palette nord
```

`out/compare-themes.png` : le même écran en rose-pine (clair), gruvbox, nord et kanagawa.

## Du POC au vrai fork goose

Ce crate est volontairement **isolé du fork** : la seule pièce simulée est `src/app.rs`
(`App::advance()` / `start_reply()` fabriquent les événements). Dans le fork
`aaif-goose/goose` :

1. nouveau crate `crates/geezer` (ce code) dans le workspace — `goose-cli` reste intact,
   `goose update` n'écrase rien ;
2. ajouter `ratatui = "0.30"` dans `Cargo.toml` (crossterm 0.29 est déjà là, même backend) ;
3. remplacer `app.rs` par un adaptateur qui consomme le flux `AgentEvent`
   (`crates/oi-kit-agent/src/events.rs` : `Message`, `Usage`, `MessageUsage`,
   `McpNotification`, `HistoryReplaced`) et la session goose :
   - `Message` → `Role::User` / `Role::Assistant` (streaming = delta en cours)
   - `Usage` / `MessageUsage` → `tok_hist`, `tok_now`, tokens, coût, gauge contexte
   - tool calls → `ToolInfo` (status Running/Done/Error, sortie, durée)
   - confirmations de tools / élicitation → boîte y/n/a au-dessus de l'input
4. réutiliser le builder de session de `goose-cli` (`session/builder.rs`) pour
   provider, modèle, extensions, reprise de session (`--resume`).

Le rendu (`src/ui.rs`), le thème (`src/theme.rs`) et l'export (`src/snapshot.rs`)
sont indépendants du backend : rien à changer côté visuel une fois branché.

## Licence

- goose : Apache-2.0 ; ce POC : Apache-2.0.
- SuperSeedr : GPL-3.0-or-later — ici on ne copie aucun code, seulement l'inspiration
  visuelle et les valeurs de palette (fichier de thème de l'utilisateur).
  Si du code SuperSeedr est copié plus tard dans le fork, le fork devra passer GPLv3.
