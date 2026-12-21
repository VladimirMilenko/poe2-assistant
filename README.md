# PoE2 Assistant

A local, in-game companion for Path of Exile 2. It compares your character with your target build. When you copy an item in game, it tells you right away whether to equip it and what changes. It also shows where you're drifting from the build. Every number comes from **Path of Building Community (PoE2)'s own calculation engine**, running headless on your computer.

## Quick start (Windows)

```
npm install
npm run setup      # downloads Path of Building (PoE2) + its LuaJIT runtime, builds item data
npm run build      # builds the UI
npm start          # → http://localhost:5317   (or double-click start.cmd)
```

Then open the page:

1. **Target build:** paste a PoB code, a pobb.in / poe.ninja link, or load the **.build** file from the in-game planner.
2. **Your character:** paste a PoB code of your character (in PoB: *Import → your account → character*, then *Export*). This gives the assistant your exact tree, gems and gear.
   - Without it, the assistant assumes you follow the plan's tree and skills, and uses the items you paste.
3. **Campaign progress:** pick the act you're in. This sets the resistance penalty PoB applies.
4. **New drops:** tick **Watch clipboard** and press Ctrl+C on items in game. A verdict appears right away, with a desktop notification if you turn that on.

## Native app (Rust + GPUI)

`rust/` is a native rewrite of the whole app. It's one `.exe`, with no Node, browser or Electron at runtime. Double-click **start-native.cmd**, or run `cd rust && cargo run --release`.

- Same features as the web version: Home, Check an item, Combat, Gear, Skills, Passive tree, Stats and Setup.
- Built-in overlay: transparent, always on top, click-through except over its cards, and the cards can be dragged.
- Tray icon, plus global hotkeys:
  - **Ctrl+Shift+Space** shows or hides the overlay;
  - **Ctrl+Shift+X** checks the item on the clipboard.
- Path of Building's Lua engine still does all the game math. It runs in a child process (`poe2-helper.exe --pob-host`) that loads PoB's own `lua51.dll`.
- Everything else is Rust: item engine, combat model, advice, PoE account OAuth, game-log watcher, clipboard watcher and the Claude coach.
- It reads and writes the same files as the web version (`.cache/app-state.json`, `.cache/character.json`, `config.local.json`), so your setup carries over.
- `poe2-helper.exe --selftest [plan] [character]` runs the whole pipeline headless against `test/fixtures`.
- If `data/gamedata.json` is missing, it is exported from the installed PoB. You can also rebuild it in Setup → *Rebuild item data*.

### Native-only features

**Stat values (Gear tab).**
- Shows one good roll at your level of every relevant stat, measured on your character. For example, "+2 to Level of all Projectile Skills → +15% damage" or "+47 to maximum Life → +6% tankiness".
- Each stat also lists the slots it can roll on.

**Crafting tips.**
- For every worn item, it shows open prefix and suffix slots (for an Exalted Orb), quality to add, and a missing rune socket (Artificer's Orb).
- For drops, it shows a craft path for a good normal or magic base. If the item isn't for you, it tells you to salvage it or sell it.

**Trade links.**
- "Find one on trade" opens the official PoE2 trade site.
- The search uses the slot's item category, at most your level, and the realistic rare's mods (at least half of them, at decent rolls).
- Your league comes from the synced character.

**Loot filter (Setup).**
- Writes `Documents\My Games\Path of Exile 2\PoE2 Assistant.filter`, highlighting:
  - rares on your build's best bases;
  - rares of item types you wear;
  - crafting bases;
  - uncut gems;
  - runes your gear can use;
  - levelling currency.
- It goes on top of the filter you already use: pick it in the list, and everything we don't match falls through to it.
- Optionally hides normal and magic gear of item types your build never wears.
- It is rewritten when your level or build changes. Select "PoE2 Assistant" once in the game's options.

**Journey tab.**
- **Passive points check:** counts allocated points against level points and quest points. It flags unspent points, and "missed?" rewards from earlier acts.
- **Permanent campaign rewards checklist (PoE2 1.0):** 24 passive points, 100 spirit, resistances and more.
- **Coming up in your build:** gems the build uses that you don't have yet, later tree and gear stages, and plan items by level.
- **Journal:** level-ups (from the game log, with levelling pace) and deaths.

**Death post-mortem.**
- When the game log says you died, PoB's maximum-hit numbers name your weakest damage type.
- It adds uncapped resistances, being under-levelled for the area (area level comes from the log), and missing spirit.
- The result shows on Home, in the Journal and on the overlay.

**Ask the coach (chat).**
- Claude answers questions about your character.
- It measures what-ifs with Path of Building before answering. Its tools are: try an item, try a support set, try a passive notable (with its path), and stat values.
- Prompt caching keeps follow-up questions cheap.

**Saved setups.**
- Save several build + character combinations and switch between them with one click (Setup).

**Path of Building updates.**
- On start it checks the PoB checkout against its branch. Setup → *Update now* updates it, restarts the engine and rebuilds item data.
- A packaged exe without PoB installs it by itself on first run (needs git).

**Game art.**
- Items and skill gems use their official pictures. The links come with your synced character, and the pictures are cached in `.cache/art`.
- Passive nodes use Path of Building's own icon sheets (BC1 textures, decoded once).
- The tree draws PoB's real arcs, with framed node art and a glow on your path and on the next wins.

**Batch checks and kept items (Check an item).**
- Paste several items (one Ctrl+C each) to rank them all. *Scan my backpack* checks the backpack from your last account sync. The account API only shares characters, not stash tabs, and it may leave the backpack out.
- Items marked "keep for later" are re-checked when you level up. You get a note when one becomes an upgrade.

**What to do with an item.**
- Every check ends with one of: equip it, stash it until level N, sell it on trade, craft on it, or vendor it.
- *Price check* searches the trade site for similar items (the same unique, or most of its mods at 85% of its rolls) and shows the cheapest listings.

**Respec plan (Passive tree).**
- Lists off-build branches that are cheap to lose, cheapest first.
- Shows their gold cost at your level, from the game's own respec price table via PoB (ascendancy points cost 5×).
- Shows which build notables to spend the points on.

**Charms and flasks (Gear).**
- Shows what you have equipped, and your charm slots (belt plus the Act 2 reward).
- Suggests charms against what threatens you (your lowest resistance, freeze, stun, shock).
- Suggests bigger flask bases you can use now. Charm and flask data comes from PoB.

**Weapon swap (Gear).**
- Shows your second weapon set, and what the build puts there.

**Pace (Journey).**
- The act comes from the game log's area ids ("G3_…" means Act 3). It is also used to keep the resistance penalty right as you progress.
- Shows time per act next to your other characters' times, experience per hour (from account syncs), levels per hour, and a warning when you're under- or over-levelled for the area.

**Boss prep (Journey).**
- Before the act's boss: resistances with the act penalty, your weakest damage type (PoB's maximum hit), life, life flask, stun and freeze charms, and damage.
- *Ask the coach about the act boss* gets the boss's mechanics from the coach.

**App and Windows (Setup → App).**
- **Self-update:** set the update source to a GitHub `owner/repo` (latest release .zip) or a folder with a newer packaged build (its `version.txt`). The app updates and restarts; your settings and PoB stay.
- **Start with Windows:** starts hidden in the tray (`--tray`). The overlay shows while the game runs and hides when it closes.
- **Close to tray:** closing the window keeps the app running.
- **Start-menu entry, Copy diagnostics and Open log folder:** *Copy diagnostics* copies the version, status and log tail, with API keys redacted.
- PoB and app updates are checked at start and every 6 hours. A PoB update shows on Home with *Update & recalculate*.
- With two or more saved setups, the sidebar switches between them.

**Log file:** `.cache/poe2-helper.log` (errors, panics).

### Testing and packaging

- `cargo test`: unit tests (log parsing, trade query, filter blocks, campaign data, journal).
- `poe2-helper.exe --selftest --regress`: the full pipeline plus every feature above, on the fixture character.
  - It compares key numbers (±3%) and decisions (verdicts, advice, bases, top stats) with `test/fixtures/native-regress.json`.
  - Add `--update` to accept intended changes.
  - Add `--net` for the trade API (searches and a real price check) and the coach request shape.
- `poe2-helper.exe --self-update`: headless update check and apply from the configured source.
- `powershell -ExecutionPolicy Bypass -File scripts\package-native.ps1`: builds a release and packs `dist-native\PoE2-Assistant.zip`. The zip holds the exe, the item data and a readme; PoB is downloaded on first start.

## Combat: how your damage actually works

The **Combat** tab (and every number in the app) is based on a realistic fight, not PoB's default "everything off":

- **How you fight:** pick *Clearing*, *Bosses* or *Pinnacle bosses*. Item verdicts, gear, passives and skills all follow this choice.
- **Your damage, explained:** damage split by type, hit × speed, crit, accuracy, chill, freeze build-up, shock, armour break, ignite. All are read from PoB's calculation of your main skill.
- **Situations:** PoB's own relevance check finds every condition your passives, gear and supports use, such as "frozen an enemy recently", "killed recently" or "enemy shocked".
  - The assistant switches a situation on when your build causes it in that kind of fight. For example, freeze is on for normal monsters but not bosses, because PoB shows ~96% freeze build-up per hit vs ~3% on bosses.
  - It shows what each situation is worth, and you can flip any of them.
- **What helps you most:** PoB adds one typical roll of each relevant stat to your character and measures the change. The gear suggestions and vendor searches use these measured values instead of generic weights.

## In-game overlay

Run `overlay.cmd` (or `npm run overlay`). It also starts the assistant server if needed.

- **Item verdicts:** press **Ctrl+C on an item in the game**. A card appears at the top of the screen with "Equip it / Skip it / Keep it for later", what you gain or lose, and warnings (lost resistances, unmet attributes, spirit). It hides by itself after a few seconds.
- **"What I'm lagging" panel** (left side): failing checks (resistances, spirit, attributes, gem levels, movement speed), your next three steps, and your weakest gear slot. It refreshes when your character syncs.
- **Hotkeys:** `Ctrl+Shift+Space` shows or hides the panel; `Ctrl+Shift+X` dismisses a verdict.
- **Moving the cards:** drag either card by its header (grip icon) to put it wherever suits your screen. Positions are remembered; the tray menu has **Reset overlay positions**, plus open the full assistant and quit.
- **Game window mode:** set PoE2 to **Windowed Fullscreen**. Overlays can't draw over exclusive fullscreen.
- **Safety:** the overlay never takes focus or sends input to the game. It only reads the clipboard and talks to the local assistant.
- **Shared setup:** your setup is shared with the browser app (stored in `.cache/app-state.json`), so set things up once in either place.

## Automatic character tracking

- **Connect PoE account** (in Setup). This is the same pathofexile.com sign-in Path of Building uses: its OAuth client, PKCE, and a redirect to `localhost:49082–49084`.
  - The assistant downloads your character (gear, passives, gems) and imports it with PoB's own importer.
  - It picks your main skill as the socket group with the highest DPS.
  - Tokens and the last character snapshot stay in `config.local.json` and `.cache/` on your computer.
- **Auto-sync:** every 5–30 minutes as a fallback. GGG's rate-limit headers and `Retry-After` are respected, and automatic syncs are at least a minute apart.
- **Game log (Client.txt):** found automatically. The assistant checks the usual install folders on every drive, Steam libraries (from the registry), Windows' installed-programs list and the running game process. If it isn't found yet, it keeps looking every 30 s, so starting the game is enough. It triggers a sync on:
  - level-ups (about 30 s later);
  - zone changes (town, hideout, next area), which is when people usually swap gear.
- **After an item check:** about 45 s after a check says "Equip it", and right away when you click "I equipped it".
- The page re-analyses itself whenever the character changes.

The AI coach uses **Claude Sonnet 5.5** by default. Set `POE2_HELPER_MODEL=claude-opus-5-5` to use Opus.
- **Caution:** this borrows PoB's API client registration for personal use. GGG could consider that outside their API terms, so keep sync intervals relaxed.

## What it does

| | How |
|---|---|
| **Character sheet**: DPS, life/ES/mana, EHP, resistances, armour/evasion, movement speed, attributes vs requirements, spirit | PoB, from your tree + gear + gems |
| **New drop verdict**: DPS / EHP / life / resistances / movement deltas; attribute or spirit problems the swap would cause; "keep for later" if the level requirement is too high; how close it is to a realistic rare and to the plan's item | PoB recalculates with the item swapped in (rings are tried in both slots) |
| **Gear, slot by slot**: your item, the plan's item with the guide author's notes, and the **realistic rare for your level** (real affix tiers on the best base you can wear), plus vendor-search string and rune suggestions | Item engine builds the rare from PoB's mod/base data; PoB values it |
| **Skills & supports**: plan vs yours, missing supports, support tier upgrades (I → II), gems below the level you can use, and the measured gain of switching to the plan's supports or levelling your gems | PoB "what-if" on your character |
| **Passive tree**: the next plan notables ranked by **value per point, including the path**, and your off-plan notables with their real value (respec candidates) | PoB node-power calculation |
| **What to do next**: one ranked list combining everything above | `src/lib/assess.ts` |
| **AI coach** (optional): Claude reads the full analysis and writes a prioritised plan and drop verdicts | Anthropic API key in Settings |

## Architecture

```
server.mjs                Node server: API, clipboard watcher, serves the React UI
pob-bridge/host.mjs       child process: LuaJIT (via koffi FFI) running PoB's HeadlessWrapper
pob-bridge/bridge.lua     glue calling PoB internals: load / equip / compare / evaluateSlots / nodeImpact / skillImpact / importBuildFile
pob-bridge/assistant.mjs  sequences PoB calls into one analysis (plan vs you, divergence, slot values)
pob-bridge/buildfile.mjs  in-game planner .build → PoB item text (+ guide notes)
src/lib/engine.js         item engine: mod templates, tiers per item level, realistic rares, bases, runes, vendor search
src/lib/assess.ts         verdicts and ranked advice from PoB numbers
src/components/*          React UI (Vite + TypeScript)
vendor/pob                Path of Building PoE2 source (not modified)
```

The value of a change is `ln(DPS ratio) + 0.8·ln(EHP ratio) + 1.5·Δmovement speed`, roughly a percentage gain. It ranks gear, passives and gems on one scale.

## Keeping it current

- `npm run update-pob`: pull the latest Path of Building (new patches, uniques, skills). Restart afterwards.
- Settings → *Update item data*: refresh mod tiers, bases and runes.

## Development

- `npm run dev`: server with Vite hot reload.
- `npm test`: item-engine tests, PoB bridge test and full assistant test. Put your own plan and character in `test/fixtures/target.build` and `test/fixtures/user-build.txt` (both git-ignored).
- `npm run typecheck`

macOS/Linux: install LuaJIT and luautf8 (`brew install luajit`, or `apt install libluajit-5.1-2 lua-utf8`). Set `LUAJIT_LIB` if the library is in a non-standard place.
