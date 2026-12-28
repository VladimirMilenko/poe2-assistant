# PoE2 Assistant

A levelling companion for Path of Exile 2, for Windows. It looks at your character, tells you the next thing that makes it stronger, and says how much it gives. Copy an item in the game and you see right away whether to wear it.

Every number comes from **Path of Building Community (PoE2)'s own calculation engine**, running on your computer.

![Home: the plan, with what each step gives](docs/screenshots/home.png)

**[Download the latest version](https://github.com/VladimirMilenko/poe2-assistant/releases/latest)**: unzip it and run `PoE2 Assistant.exe`. On its first start it downloads Path of Building (about 30 MB). The app isn't signed yet, so Windows may warn you the first time.

To check that a download was built from this code by GitHub: `gh attestation verify PoE2-Assistant.zip --repo VladimirMilenko/poe2-assistant`.

## What it looks like

**Is this item better?** Press Ctrl+C on it in the game. The answer shows over the game, and the app has the details.

![Check an item](docs/screenshots/item.png)

| Over the game: what to do next | Over the game: the item you just copied |
|---|---|
| ![Overlay with the next step](docs/screenshots/overlay.png) | ![Overlay with an item check](docs/screenshots/overlay-item.png) |

**Which passives next?** The path to take, what it gives, and what your build takes later.

![Passive tree](docs/screenshots/tree.png)

**What's weak in your gear?** What a better item would add in each slot, and a search for what's for sale within your budget.

![Gear](docs/screenshots/gear.png)

**Through the campaign?** In maps you want 75% fire, cold and lightning resistance, but getting there can cost a lot of damage. The app works out both ways for your character, shows where each leads, and lets you decide. It also names the next boss on the way to the end of the story, and checks waystones against your numbers.

![Maps: resistances first, or more damage](docs/screenshots/maps.png)

<details>
<summary><b>More pictures</b>: the next boss, skills, campaign rewards</summary>

**The next boss:** what it hits with, and a plan to get ready for it.

![The next boss](docs/screenshots/boss.png)

**Skills:** gems to level up and support sockets left empty.

![Skills](docs/screenshots/skills.png)

**Journey:** the permanent campaign rewards you haven't picked up.

![Journey](docs/screenshots/journey.png)

</details>

## On the trade site

A browser extension (Chrome, Edge, Brave and the like) shows under every listing on the official trade site what the item would do for your character: damage, tankiness, resistances, and whether it's an upgrade at all. The best buy among the results is marked.

To install it, open **Setup, Extras, On the trade site** in the app and follow the four steps there. The app has to be running: it does the calculating.

The extension reads the listings your browser has already loaded, so it makes no requests to the trade site. It talks only to the app on your PC, and the app answers only this extension. The code is in [`browser-extension`](browser-extension).

## Quick start (Windows)

- **Packaged app:** unzip `PoE2-Assistant.zip` (from the GitHub releases) and run `PoE2 Assistant.exe`. It updates itself from the latest release.
- **From source:** double-click `start.cmd`, or run `cd rust && cargo run --release` (needs Rust: https://rustup.rs).
- On first start the app downloads Path of Building (PoE2) and its LuaJIT runtime by itself, then exports the item data from it.

Then, in Setup:

1. **Target build:** paste a PoB code, PoB XML or a link, or load a **.build** file from the in-game planner. Links that work:
   - **Build sites** (the same list Path of Building imports from): Maxroll (`maxroll.gg/poe2/pob/…`), pob.codes, pobb.in, poe.ninja, poe2db, Pastebin and Rentry.
   - **Links to .build files** (in-game planner downloads, Mobalytics and others).
   - **Any other page:** a guide, or a Reddit or forum post. The app scans it for one of those links, a .build link or a PoB code pasted inline.
   - Sites that block apps from reading their pages (Mobalytics guide pages, for example): use the page's *Copy PoB* button and paste the code, or load its .build download.
2. **Your character:** connect your PoE account (recommended: it tracks your character by itself), or paste a PoB code of your character.
3. **Campaign progress:** pick the act you're in (the game log keeps it current). This sets the resistance penalty PoB applies.
4. **New drops:** switch on *Check items I copy in game* and press Ctrl+C on items in game. A verdict appears in the app and on the overlay.

## The app (Rust + GPUI)

It's one `.exe`, with no Node, browser or Electron.

- **Tabs:** Home, Check an item, Journey, Ask the coach, Gear, Skills, Passive tree, Combat, Stats and Setup.
- **Overlay:** transparent, always on top, and click-through except over its cards, which can be dragged.
- **Tray icon and global hotkeys:**
  - **Ctrl+Shift+Space** shows or hides the overlay;
  - **Ctrl+Shift+Page Down** shows the overlay's next piece of advice;
  - **Ctrl+Shift+X** checks the item on the clipboard.
- **Path of Building's Lua engine does all the game math.** It runs in a child process (`poe2-helper.exe --pob-host`) that loads PoB's own `lua51.dll` and our `pob-bridge/bridge.lua`, which is compiled into the exe.
- **Everything else is Rust:** item engine, combat model, advice, PoE account OAuth, game-log watcher, clipboard watcher, trade, and the Claude coach.
- **Data:**
  - settings and history: `.cache/app-state.json`, `.cache/character.json`;
  - secrets (API key, account tokens): `config.local.json`, which is git-ignored.
- **Item data:** if `data/gamedata.json` is missing, it is exported from the installed PoB. Setup → *Rebuild item data* redoes it.

### Native-only features

**Stat values (Gear tab).**
- Shows one good roll at your level of every relevant stat, measured on your character. For example, "+2 to Level of all Projectile Skills → +15% damage" or "+47 to maximum Life → +6% tankiness".
- Each stat also lists the slots it can roll on.

**Crafting tips.**
- For every worn item, it shows open prefix and suffix slots (for an Exalted Orb), quality to add, and a missing rune socket (Artificer's Orb).
- For drops, it shows a craft path for a good normal or magic base. If the item isn't for you, it tells you to salvage it or sell it.

**Ways to get better gear (Home).**
- Every gear step lists how to get there, the best way first:
  - craft on the item you wear: an essence, an orb, runes, quality, or Sanguar in the first acts;
  - craft a new one from a white base;
  - buy one.
- Every result is tried on your character with Path of Building. A craft that depends on luck says so: "Better than yours roughly 1 in 3 times", with what a good result typically gives. The game keeps the real odds to itself, so these are estimates (`rust/src/craftplan.rs`).
- A sure craft that beats the other ways becomes its own step, with exactly the gain you'll get.
- *Look for one to buy* asks the trade site for that slot, only when you press it. One offer is marked *Best one to buy*, with why; each of the others says how it compares. The strongest one wins, unless another gives nearly as much for clearly less (`shop::rank`). You see what's on each one and where it lies in the seller's shop, the link opens exactly that listing, and *Travel* copies its name for the shop's search box. Empty sockets count as if the best runes were in, with what those cost; so do yours.
- Prices of currency, essences and runes come from poe.ninja, at most once an hour. Playing solo self-found, there are no prices and nothing to buy.

- *Find one like it* (on the item the build wears) searches for the guide's own item: a unique by its name, a rare by its kinds of stats. The amounts are what you can wear at your level (`like.rs`), since the guide's rolls are for the finished build. Each offer says how many of the stats it has and what it would do for you now.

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

**Saying no, and keeping promises (Home).**
- Every step of the plan can be turned down: *Not now* and *Can't get it* bring it back after three levels, *Never* leaves it out until you bring it back. The plan is worked out again without it. A list at the end of Home shows what you turned down. Kept per character and build.
- When you did a step, the app says what it gave: your character as it is now, measured against itself with that one thing undone. The results are listed on the Journey tab.
- If at least five rares you put on gave clearly less than the ones the plan looked for, gear counts for less when steps are put in order (never less than half), and the plan says so.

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
- A packaged exe without PoB downloads it by itself on first run: only the files it needs, each checked against GitHub's checksum. An update downloads only what changed (`rust/src/update.rs`).

**Game art.**
- Items and skill gems use their official pictures. The links come with your synced character, and the pictures are cached in `.cache/art`.
- Passive nodes use Path of Building's own icon sheets (BC1 textures, decoded once).
- The tree draws PoB's real arcs, with framed node art and a glow on your path and on the next wins.

**Batch checks and kept items (Check an item).**
- Paste several items (one Ctrl+C each) to rank them all. *Scan my backpack* checks the backpack from your last account sync. The account API only shares characters, not stash tabs, and it may leave the backpack out.
- Items marked "keep for later" are re-checked when you level up. You get a note when one becomes an upgrade.

**What to do with an item.**
- Every check ends with one of: equip it, stash it until level N, sell it on trade, craft on it, or vendor it.
- An upgrade that needs work shows all of it as pictures: the item and its price, plus each orb and rune in the order to use them, and what it costs together.
- Flasks and charms are compared with their modifiers: how much you get back in the first 2 seconds, per use and until it's empty, and how fast it refills. A charm is only compared with one of the same kind. How much each part counts is a rule of thumb (`rust/src/flask.rs`).
- Sockets count: a new item is also tried with the best runes in it (and an Artificer's Orb where it can still get a socket), and so is what you wear. One that's only behind because its sockets are empty says "Finish it first", with the runes to use.
- The plan has steps of their own for runes in what you wear, where a socket is free or an orb adds one.
- *What it sells for* says what sets the item apart (top stats and how close they are to the best possible, or how good a unique's roll is), and on a click what others ask for one with stats like that. The backpack check lists what others may pay for.

**Shopping list (Gear).**
- Pick a budget (Exalted Orbs). For each slot, highest build priority first, it searches the trade site for the slot's realistic rare that you can wear now, at most your budget.
- Instant buyout comes first, in every search: you travel to the seller's hideout and buy, without waiting for an answer. Sellers in person are only asked for when instant buyout has nothing better, and those items say "Sold in person".
- The cheapest listings are tried on your character with Path of Building, and the buys are ranked by gain per Exalted Orb. A greedy pick fills the budget (one item per slot).
- *Copy message* copies the seller message, to paste in the game chat. With your trade site session (Setup, *Trade in one click*), *Travel* takes your character to the seller's hideout and *Whisper* has the game write to the seller: the same requests the trade site's own buttons send, one per click. What the site answered is in the log file.
- Requests are paced by the limits the trade site reports in its headers, so a long search never trips a lockout.

**Uniques worth getting (Gear).**
- Every unique you can wear at your level (Path of Building's unique database) is tried in your gear.
- The upgrades come first, with their cheapest trade price.

**Waystone check (Check an item / overlay).**
- Ctrl+C a waystone. Every mod is rated against your numbers: extra elemental damage against that resistance, penetration and lower resistance caps against your lowest, crits against your life, freeze and stun against your charms, recovery penalties.
- It adds the area level (tier + 64) against yours, and the rewards (quantity, rarity, pack size).
- Result: *Run it*, *Run it carefully* or *Risky for you*.

**How you play (Setup → App).**
- Trade or solo self-found, softcore or hardcore. The league decides by default.
- Solo self-found hides trade (price checks, shopping list, trade links, unique prices), and items you don't need say "salvage or vendor".
- Hardcore counts tankiness twice as much in every recommendation (items, stats, passives).

**Upgrade alert.**
- When an item you Ctrl+C in game is an upgrade, the app chimes and the overlay card pulses green.

**Overlay.**
- A HUD with your damage, life, tankiness and lowest resistance, then what to watch out for and the next three steps.
- The item card is tinted by the verdict. Both cards can be dragged and remember their place.

**What the plan covers besides gems, gear and passives.**
- **Ascendancy:** unspent points when they're certain (none spent yet, or an odd number), otherwise your next two. It follows the build. Without one it takes what measures best, and names the passives Path of Building has no number for.
- **Jewels:** jewels you own go in your sockets first, then the two stats to look for. A socket close by is suggested when its points beat the other ones.
- **Weapon set points:** points left for the weapon set your main skill uses. Passives of the other set are never called useless.
- **Charms and flasks:** an empty charm slot, or a flask that's far behind. These have no gain, and it says so.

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

**The next boss (Home).**
- Shows who is next: the boss of the area you're in (from the game log), or the one that ends the act. The log doesn't say when a boss dies, so it counts as passed once you go on to a higher-level area; *I've beaten it* does it by hand.
- Says what it hits with and the biggest hit of that kind you survive, next to your other types. The app never claims to know how hard a boss hits. The damage types are estimates from the game's data and guides (`rust/assets/bosses.json`) and only steer the plan.
- *Get ready for this fight* makes the plan aim at it: everything is measured against a boss, and surviving its kinds of damage counts on top (`rust/src/boss.rs`). Items and charms you own that only help there are steps too. It goes off by itself once you're past the boss.

**Boss prep (Journey).**
- Before the same boss: what to watch out for, the resistances that matter there with the act penalty, life, life flask, stun and freeze charms, and damage.
- *Ask the coach* gets the boss's mechanics from the coach.

**App and Windows (Setup → App).**
- **Self-update:** release builds from GitHub Actions update themselves from this repository's latest release. You can also set the update source to a GitHub `owner/repo` (latest release .zip) or a folder with a newer packaged build (its `version.txt`). The app updates and restarts; your settings and PoB stay.
- **Start with Windows:** starts hidden in the tray (`--tray`). The overlay shows while the game runs and hides when it closes.
- **Close to tray:** closing the window keeps the app running.
- **Start-menu entry, Copy diagnostics and Open log folder:** *Copy diagnostics* copies the version, status and log tail, with API keys redacted.
- PoB and app updates are checked at start and every 6 hours. A PoB update shows on Home with *Update & recalculate*.
- With two or more saved setups, the sidebar switches between them.

**Log file:** `.cache/poe2-helper.log` (errors, panics).

### Testing and packaging

- `cargo test`: unit tests (log parsing, trade query, filter blocks, campaign data, journal).
- `poe2-helper.exe --selftest --regress`: the full pipeline plus every feature above, on the fixture character. `--sweep` also checks the advice for 1 to 16 unspent points.
  - It compares key numbers (±3%) and decisions (verdicts, advice, bases, top stats) with `test/fixtures/native-regress.json`.
  - Add `--update` to accept intended changes.
  - Add `--cover` to try every ascendancy passive, a jewel, a jewel with a radius and weapon set points, and compare with really taking them (about 40 s).
  - Add `--net` for the trade API (searches and a real price check) and the coach request shape.
- `poe2-helper.exe --self-update`: headless update check and apply from the configured source.
- **Releases:** bump `version` in `rust/Cargo.toml`, commit, then `git tag vX.Y.Z && git push origin vX.Y.Z`. GitHub Actions tests it, tries a first start without git, packages and publishes the release, and records how it was built; installed apps pick it up within 6 hours (or Setup → App → *Check now*).
- `powershell -ExecutionPolicy Bypass -File scripts\package-native.ps1`: builds a release and packs `dist-native\PoE2-Assistant.zip`. The zip holds the exe, the item data and a readme; PoB is downloaded on first start.

## Combat: how your damage actually works

The **Combat** tab (and every number in the app) is based on a realistic fight, not PoB's default "everything off":

- **How you fight:** pick *Clearing*, *Bosses* or *Pinnacle bosses*. Item verdicts, gear, passives and skills all follow this choice.
- **Your damage, explained:** damage split by type, hit × speed, crit, accuracy, chill, freeze build-up, shock, armour break, ignite. All are read from PoB's calculation of your main skill.
- **Situations:** PoB's own relevance check finds every condition your passives, gear and supports use, such as "frozen an enemy recently", "killed recently" or "enemy shocked".
  - The assistant switches a situation on when your build causes it in that kind of fight. For example, freeze is on for normal monsters but not bosses, because PoB shows ~96% freeze build-up per hit vs ~3% on bosses.
  - It shows what each situation is worth, and you can flip any of them.
- **What helps you most:** PoB adds one typical roll of each relevant stat to your character and measures the change. The gear suggestions and vendor searches use these measured values instead of generic weights.

### Minion builds

Path of Building calculates one minion. When your main skill is a minion skill, the app counts them all (`pob-bridge/army.lua`):

- **Reserved one by one** (skeletons, spectres): the number in your PoB file if you set one there; otherwise one of each kind, and as many more of your main minion as the spirit left over pays for. The account API doesn't say how many you summoned.
- **With a limit** (zombies, raging spirits, bone constructs, wolf packs): the limit, or fewer if they run out sooner than you can make them. Minions made from corpses only count on bosses when they are your main skill.
- **Companions and other single minions:** one.
- Other minion skills with at least a tenth of the damage are added up the way PoB's Full DPS does it.
- Every hypothetical counts again, so spirit, reservation efficiency, limits and gem levels are worth what they really add. Pages say "about" when the number is assumed.

## In-game overlay

- **Item verdicts:** press **Ctrl+C on an item in the game**. A card appears with what to do with it, what you gain or lose, and warnings such as lost resistances, unmet attributes or spirit. A waystone gets the waystone check instead.
- **HUD:** your damage, life, tankiness and lowest resistance, failing checks, and your next three steps.
- **Moving the cards:** drag either card by its header. Positions are remembered.
- **Game window mode:** set PoE2 to **Windowed Fullscreen**. Overlays can't draw over exclusive fullscreen.
- **Safety:** the overlay never takes focus or sends input to the game. It only reads the clipboard.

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
- The app re-analyses itself whenever the character changes.

The AI coach uses **Claude Sonnet 5.5** by default. Set `POE2_HELPER_MODEL=claude-opus-5-5` to use Opus.
- **Caution:** the app signs in with Path of Building's registration at GGG, because GGG isn't taking new ones at the moment. GGG or the Path of Building team may object, and account sign-in would stop working then; a Path of Building code of your character still would. Keep sync intervals relaxed.

## What it does

| | How |
|---|---|
| **Character sheet**: DPS, life/ES/mana, EHP, resistances, armour/evasion, movement speed, attributes vs requirements, spirit | PoB, from your tree + gear + gems |
| **New drop verdict**: DPS / EHP / life / resistances / movement deltas; attribute or spirit problems the swap would cause; "keep for later" if the level requirement is too high; how close it is to a realistic rare and to the plan's item | PoB recalculates with the item swapped in (rings are tried in both slots) |
| **Gear, slot by slot**: your item, the plan's item with the guide author's notes, and the **realistic rare for your level** (real affix tiers on the best base you can wear, with the up to four stats PoB says help you most), plus vendor-search string and rune suggestions | Item engine builds the rare from PoB's mod/base data; PoB values it |
| **Skills & supports**: plan vs yours, missing supports, support tier upgrades (I → II), gems below the level you can use, and the measured gain of switching to the plan's supports or levelling your gems | PoB "what-if" on your character |
| **Passive tree**: the next plan notables ranked by **value per point, including the path**, and your off-plan notables with their real value (respec candidates) | PoB node-power calculation |
| **What to do next**: one ranked list combining everything above | `rust/src/assess.rs` |
| **AI coach** (optional): Claude reads the full analysis, answers questions and measures what-ifs with PoB | Anthropic API key in Setup |

## Architecture

```
rust/src/pob.rs           child process host: PoB's LuaJIT running HeadlessWrapper + bridge.lua, JSON over pipes
pob-bridge/boot.lua       runs before PoB starts: skips loading its item browser's database
pob-bridge/bridge.lua     glue calling PoB internals: load / equip / compare / evaluateSlots / nodeImpact / uniques …
rust/src/assistant.rs     sequences PoB calls into one analysis (plan vs you, divergence, slot values)
rust/src/engine.rs        item engine: mod templates, tiers per item level, realistic rares, bases, runes
rust/src/boss.rs          the next boss, and what a fight adds to the value of a change
rust/src/assess.rs        verdicts and ranked advice from PoB numbers
rust/src/buildfile.rs     in-game planner .build → PoB item text (+ guide notes)
rust/src/buildsites.rs    builds from links (build sites, guide pages, .build files)
rust/src/trade.rs, shop.rs  trade searches (paced by the site's rate-limit headers), shopping list, unique finder
rust/src/waystone.rs      waystone mod check
rust/src/ui/*             GPUI interface and overlay
vendor/pob                Path of Building PoE2 source (not modified; downloaded on first start)
```

The value of a change is `ln(DPS ratio) + w·ln(EHP ratio) + 1.5·Δmovement speed`, roughly a percentage gain, with w = 0.8 (1.6 in hardcore). It ranks gear, passives and gems on one scale.

## Keeping it current

- **Path of Building:** checked at start and every 6 hours. Home or Setup → *Update & recalculate* pulls the latest PoB (new patches, uniques, skills) and rebuilds the item data.
- **The app:** updates itself from the latest GitHub release (Setup → App).

## Development

- `cd rust && cargo test`: unit tests.
- Pictures for this page (`docs/screenshots`): `cargo run --release --features shots -- --shots <folder> --wait 60 --tabs home,item,gear,tree,skills,journey,hud,verdict` draws every page to a file, without a visible window. Look at them before you publish them: they show your own character.
- `poe2-helper.exe --selftest --regress [--net]`: the full pipeline on the fixture character (see Testing and packaging).
- Network check of build links: `POE2_BUILD_URLS="url1 url2" cargo test live_links -- --ignored --nocapture`.
- Put your own plan and character in `test/fixtures/target.build` and `test/fixtures/user-build.txt` (both git-ignored) to run the self-test on them.

## Privacy

Everything is kept in the app's own folder, except the loot filter, which goes where the game looks for it, if you switch it on. There is no server of ours, and nothing is collected. The app talks to:

- **pathofexile.com:** your characters, if you connect your account; the trade site, when you search, press a seller's button or open the Gear page (it looks for upgrades by itself, at most every 30 minutes, and never in solo self-found). Your sign-in goes only there.
- **poe.ninja:** prices, about once an hour. It is told the league's name.
- **github.com:** Path of Building, and new versions of the app.
- **web.poecdn.com:** the game's own pictures of your items and gems.
- **Build sites:** only for a link you paste.
- **anthropic.com:** only if you enter an API key for the coach, or have one in `ANTHROPIC_API_KEY`. It gets your question and your character's numbers.

## Licence

[MIT](LICENSE). What comes from Path of Building and others is listed in [THIRD-PARTY-NOTICES.md](THIRD-PARTY-NOTICES.md).

This product isn't affiliated with or endorsed by Grinding Gear Games in any way.
