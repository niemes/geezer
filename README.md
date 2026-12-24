# geezer — custom goose TUI « Claude Code × SuperSeedr »

UI terminal custom pour **goose** : le côté épuré et inline de Claude Code
(transcript qui défile, input en bas) + le côté spectaculaire de SuperSeedr
(panneaux bordés, gauges, sparklines, hélice d'ADN, animations).

C'est un **vrai harness goose** : le moteur goose (crates `goose`/`oi-kit-*`) est
**embarqué dans le binaire** et tourne dans le même processus que la TUI (runtime
tokio interne + serveur ACP de goose relié par socket Unix, même JSON-RPC que
`goose acp`). Aucun sous-processus `goose` n'est lancé au démarrage et le binaire
`goose` n'est plus requis pour utiliser geezer. Il utilise **ta config goose
existante** (provider, modèle, extensions, `~/.config/goose/config.yaml`, sessions
`~/.local/share/goose/sessions/sessions.db`) : les sessions créées dans geezer sont
visibles depuis `goose` et inversement.

100 % ratatui 0.30 + crossterm 0.29, un seul binaire Rust (~80 Mo, moteur goose inclus).

### Mettre à jour goose embarqué

Le moteur est épinglé par le tag git dans `Cargo.toml` (`aaif-goose/goose`) :

```bash
scripts/bump-goose.sh v1.65.0     # met à jour le tag + GOOSE_VERSION, rebuild
# ou à la main : éditer le tag dans Cargo.toml, puis `cargo build --release`
```

Le binaire `~/.local/bin/geezer` est un lien vers `target/release/geezer`, donc
c'est immédiat. Pour comparer avec un goose externe (mode historique
sous-processus `goose acp`) : `GEEZER_EXTERNAL_GOOSE=1 geezer`.

## Fonctionnalités (POC)

- écran d'accueil à l'ouverture (conversation vide) : logo ASCII oie à corne de licorne en dégradé multicolore façon carte GEEZER + message de bienvenue
- hélice d'ADN animée en braille dans le bandeau bas (vitesse ∝ tok/s)
- cartouche modèle : effort ▰▰▰▰▱, thinking tokens, provider
- contexte (gauge + %), git réel dans la ligne du bas (branche, dirty, ±fichiers, +/−, commit), mode d'approbation

![preview](preview.png)

## Installer

```bash
# build + lien dans ~/.local/bin (déjà dans le PATH)
cd ~/Projects/geezer
cargo build --release
ln -sf ~/Projects/geezer/target/release/geezer ~/.local/bin/geezer
```

Ensuite, n'importe où : `geezer` → ça ouvre la TUI et tu tapes ton message,
goose répond pour de vrai (texte en streaming, thinking, appels d'outils, permissions).

Prérequis : une config goose valide (`~/.config/goose/config.yaml`, provider + clés).
Le binaire `goose` dans le PATH n'est **plus** nécessaire (seulement si tu forces
`GEEZER_EXTERNAL_GOOSE=1`). Le cwd de geezer est le dossier d'où tu le lances :
`cd ~/Projects/mon-projet && geezer` → goose travaille dans ce dossier (le panneau GIT
affiche la branche git, les modifs, le dernier commit… en vrai).

```bash
geezer                              # TUI live, branchée sur `goose acp` (réel)
geezer --demo                       # TUI live en mode démo (transcript simulé, sans goose)
cargo run --release                 # idem geezer (depuis le repo)
geezer --help
```

Option visuelle : `--style mix|blocks|braille|stipple|density` — défaut **mix** :
sparklines/charts en **braille** (petits points) + gauges et barres de chargement
(tools dans le chat, contexte, effort) en **densité** (points pleins).

### Raccourcis & UX

- **Sélection/copie** : glisse la souris dans la colonne CONVERSATION pour sélectionner
  uniquement le texte du chat (surlignage en inverse) → copié automatiquement à la relâche
  (OSC 52 + `wl-copy`). `Ctrl+Y` ou `/copy` copie la dernière réponse complète.
  La sélection native du terminal reste dispo avec `Maj+glisser` (kitty).
- **Souris** : molette = scroll de la conversation (décroche le suivi, `End`/scroll bas pour recoller).
- **Input multi-ligne** : `Entrée` envoyer · `Maj+Entrée` ou `Ctrl+J` nouvelle ligne ·
  collage bracketed-paste · édition complète (`←→`, `Home/End`, `Ctrl+A/E/U/K/W`, `Alt+Retour`,
  `Suppr`) · `↑/↓` = historique des messages · `Ctrl+U` efface la ligne.
- **Commandes slash** : taper `/` ouvre la popup (commandes goose + locales), `Tab` complète,
  `↑↓` navigue. Locales : `/resume`, `/model`, `/provider`, `/clear`, `/new`, `/copy`, `/shortcut`, `/help`, `/quit`.
  `/new` démarre une nouvelle session goose et réaffiche l'écran d'accueil.
  `/shortcut` affiche la liste des raccourcis clavier dans la conversation.
- **`Maj+Tab`** : cycle le mode d'approbation goose (`auto → approve → smart_approve`),
  affiché dans le panneau MODÈLE (MODE).
- **`/resume`** : picker des sessions goose précédentes (titre, id, nb messages, date, cwd) ;
  la session est rechargée et tout l'historique (messages, appels d'outils) est rejoué.
- **`/model` / `/provider`** : picker des modèles / providers disponibles sur la session
  (via `session/set_config_option`), mise à jour live du header.
- **File d'attente** : si tu envoies un message pendant que goose travaille, il est mis en file
  et envoyé automatiquement à la fin du tour en cours.
- **Permissions d'outils** (mode `approve` / `smart_approve`) : boîte au-dessus de l'input
  avec le nom de l'outil et la commande complète, `y` autoriser une fois · `a` toujours ·
  `n` refuser. Plusieurs demandes simultanées (outils lancés en parallèle) sont mises
  en file (`2 PERMISSIONS EN ATTENTE`), la boîte passe à la suivante après chaque réponse.
- **Détail d'un outil** : clic sur une boîte d'outil dans le chat (ou `Ctrl+O` pour le
  dernier) → overlay plein écran avec la commande complète et **toute la sortie**,
  scrollable (`↑↓`, `PgUp/PgDn`, molette, `Home/End`), `Esc`/clic pour fermer.
  La boîte inline montre les 6 dernières lignes + `… +N lignes · clic ou Ctrl+O`.
- **Sessions** : panneau `SESSION` en bas à gauche (sessions récentes, cliquables) +
  `Alt+↑` / `Alt+↓` (toujours actif) ou `Alt+←` / `Alt+→` (input vide) pour passer d'une session à l'autre sans quitter ;
  la session courante est marquée `▸` et son historique est rejoué. Dans le picker `/resume`,
  `d`/`Suppr` supprime la session sélectionnée.
- **Sidebar** : `Alt+B` masque / affiche la colonne droite (la conversation prend alors
  toute la largeur).
- **Processus en cours** : panneau `⚙ PROCESSUS` (colonne droite, hauteur fixe de 5 lignes
  pour que la sidebar ne bouge pas quand un shell démarre ou finit) liste les shells et
  sous-agents en cours (spinner, chrono, type · commande). Clic sur une ligne ou `Ctrl+O`
  pour ouvrir le détail. `x` tue le shell/outil affiché (SIGTERM puis SIGKILL sur les
  descendants de `goose acp`, ou `session/cancel` pour un sous-agent qui tourne en interne),
  `s` arrête le tour entier (`session/cancel`), `Ctrl+X` stoppe tout (refuse les permissions
  en attente puis annule le tour).
- **`Ctrl+C`** : annule le tour en cours (`session/cancel`) ; au repos, quitte. `Esc` : ferme
  picker/popup, efface l'input, annule le tour, ou quitte.
- **Markdown** : titres, gras, `code inline`, blocs de code ``` avec cadre, listes, séparateurs.
- **`PgUp`/`PgDn`** : scroller la conversation (indicateur de position `n / total lignes`).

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
┌ transcript (flex) ───────────────────────────┬ sidebar droite (36)─┐
│ messages user/assistant, markdown, code      │ header GEEZER (v)   │
│ boîtes d'outils encadrées                    │ statut + sparkline  │
│ auto-scroll « suivi » / position lignes      ├─────────────────────┤
│                                              │ ⚙ processus (x tuer)│
│                                              ├─────────────────────┤
│                                              │ activité (max 5)    │
│                                              ├─────────────────────┤
│                                              │ hélice ADN · E/S    │
│                                              ├─────────────────────┤
│                                              │ SESSION             │
│                                              │  titre, id, tours   │
│                                              │  sessions ▸ clic    │
│                                              ├─────────────────────┤
│                                              │ MODÈLE              │
│                                              │  modèle · provider  │
│                                              └─────────────────────┤
├────────────────────────────────────────────────────────────────────┤
│ ✎ MESSAGE                                                          │
│ ❯ …curseur…                                                        │
├────────────────────────────────────────────────────────────────────┤
│ footer : ⎇ GIT (branche, ±fichiers, commit) + session #id          │
└────────────────────────────────────────────────────────────────────┘
```

## Animations

- boucle à pas fixe de 33 ms (30 fps) : la vitesse des animations ne dépend plus des
  événements souris/clavier (souris en mode 1000/1002/1006, sans le motion tracking 1003)
- couleurs calmes : bordures et statuts stables (vert terminé, jaune en cours/permission,
  rouge erreur) — plus de clignotement arc-en-ciel ; seuls l'hélice, les spinners et le
  curseur de streaming bougent
- hélice d'ADN braille (vitesse ∝ tok/s), sparklines de débit braille
- barre de progression + chrono du tool en cours (ratio temps / ETA)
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

## Comment ça parle à goose (ACP)

`src/acp.rs` lance `goose acp` et pilote la session :

- `initialize` → `session/new { cwd, mcpServers: [] }` → `session/prompt`
- serveur → client : `session/update` avec
  `agent_message_chunk` (texte streamé), `agent_thought_chunk` (thinking),
  `tool_call` / `tool_call_update` (boîtes d'outils, sortie, statut),
  `usage_update` (contexte `used/size`, coût), `session_info_update` (titre),
  `available_commands_update` (commandes slash)
- `session/request_permission` → boîte de confirmation au-dessus de l'input
  (réponse `selected` avec l'`optionId` correspondant)

`src/app.rs` n'est qu'un adaptateur : les événements ACP (`AcpEvent`) mettent à jour
le même état que le mode démo. Le rendu (`src/ui.rs`), le thème (`src/theme.rs`) et
l'export (`src/snapshot.rs`) sont indépendants du backend.

Limites connues du POC : l'effort (`high`) et le compteur de thinking sont indicatifs,
le thinking n'est pas déployé dans le transcript, et on ne peut pas encore supprimer
une session ni changer de modèle via un argument CLI (utiliser `/model` ou `--resume`-like `/resume`).

## Licence

- goose : Apache-2.0 ; ce POC : Apache-2.0.
- SuperSeedr : GPL-3.0-or-later — ici on ne copie aucun code, seulement l'inspiration
  visuelle et les valeurs de palette (fichier de thème de l'utilisateur).
  Si du code SuperSeedr est copié plus tard dans le fork, le fork devra passer GPLv3.
