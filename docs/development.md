# Development

## Running from the source

Hradlo needs [Rust](https://rustup.rs). On Linux, it also needs the packages `libgtk-3-dev` and
`libwebkit2gtk-4.1-dev`.

    cargo run --release                      # window with a choice of mode
    cargo run --release -- --simulator       # simulated command station and trains
    cargo run --release -- --control         # real command station of the profile
    cargo run --release -- --control --system z21 192.168.0.111
    ./tools/build_app.sh                     # macOS: builds "target/Hradlo.app"

Without `--control`, Hradlo only listens in the terminal. It then never sends commands that change
the layout to a real command station. Let only one program control the layout at the same time.

| Option | Meaning |
|---|---|
| `--system ID` | kind of the command station, see [Command stations](command-stations.md); `loconet` by default |
| `--no-window` | no window, Hradlo only prints the address for a web browser |
| `--port N` | port of the panel, 8050 by default |
| `--lan` | other devices can open the panel, they must enter the code from the terminal; in the window, this is in "Settings…" |
| `--language en`, `cs`, `de` | language for this run, see [Language](guide/start-screen.md#language) |
| `--layout NAME` | open this profile; without the option, Hradlo opens the last one |
| `--version` | print the version and end |
| `--plan FILE` | use a file with a plan instead of the profiles of the user |
| `--sim-port 5550` | fixed port of the simulator, so that another program can connect to it too |
| `--sim-flicker 32` | simulate a bad contact at a sensor |
| `--help` | all options |

## Listening in the terminal

    cargo run --release -- 192.168.1.50              # overview of the sensors
    cargo run --release -- --messages                # individual messages
    cargo run --release -- --record traffic.lnlog
    cargo run --release -- --replay traffic.lnlog

Without an address, Hradlo uses the address of the last layout.

If a sensor changes 10 times or more in one minute, Hradlo reports that it flickers. A dropout is a
"free" shorter than 4 s between two occupied states.

## Tests

    cargo test
    cargo test --lib -- --ignored   # hours of random automatic traffic, about 40 s
    cargo clippy --all-targets
    cargo fmt --check

## Source files

| File | Contents |
|---|---|
| `src/main.rs` | command line, main loop |
| `src/loconet.rs`, `src/encode.rs` | decoding received messages, building sent ones |
| `src/lbserver.rs` | connection over LbServer and its recovery |
| `src/stations.rs` | list of command stations, bridge between LocoNet and other systems |
| `src/stations/link.rs` | connections over TCP, UDP and serial ports |
| `src/stations/*.rs` | one driver for each other system; `emulators.rs` imitates the stations in tests |
| `src/state.rs` | state of the layout, sensor statistics |
| `src/lang.rs`, `src/web/lang.js` | the three languages: every text has all versions next to each other |
| `src/controller.rs` | control of locomotives and switches, command queue, safeguards |
| `src/controller/interlocking.rs` | setting, locking and releasing train routes |
| `src/controller/automation.rs` | automatic operation: drives trains by their timetables |
| `src/controller/journeys.rs` | trains sent to a track by the user: checks, start, calling off |
| `src/controller/positions.rs` | remembers where automatic trains stood and how switches lay, for the next start |
| `src/controller/programming.rs` | reading and writing CVs of decoders, checks around it |
| `src/controller/detectors.rs` | asks the sensors about their state after connecting |
| `src/controller/measuring.rs` | measuring of the speed of a locomotive, stopping times computed from it |
| `src/controller/upkeep.rs`, `src/service.rs` | hours and cleaning of locomotives, scale; what is stored about them |
| `src/pictures.rs`, `src/transfer.rs` | pictures of locomotives; a whole profile in one file |
| `src/controller/clock.rs` | model time, departures by the clock, departure board |
| `src/controller/traffic.rs` | sent and received messages in words, for the panel |
| `src/journal.rs` | record of the operation: a file for every day, reports for looking for a fault |
| `src/decoders.rs`, `src/cv.rs` | stored CV values, their changes and backups; number of a CV with its page |
| `src/catalogue.rs`, `data/decoders/` | catalogue of decoder models |
| `src/routes.rs` | finds the possible train routes in the plan |
| `src/signals.rs` | aspects of signals and the choice of the nearest one |
| `src/trips.rs` | turns a timetable into a sequence of routes and stops |
| `src/journey.rs` | finds the way of a train sent to a track |
| `src/deadlock.rs` | keeps automatic trains from blocking each other |
| `src/plan.rs` | editable layout plan |
| `src/profiles.rs`, `src/example.json` | layouts of the user in their folders; the example for the first start |
| `src/settings.rs` | what is remembered apart from the layouts, for example the language |
| `src/updates.rs` | new versions from the releases on GitHub |
| `src/window.rs` | application window |
| `src/web/start.html`, `start.css`, `start.js`, `start.svg` | start screen and the picture with running trains behind it; `start_page` in `src/window.rs` puts them into one page |
| `src/web.rs` | web server of the panel |
| `src/access.rs`, `src/web/pair.html`, `src/web/tablet.js` | code for other devices in the network; the page where they enter it; the dialog that shows it |
| `src/web/panel.html`, `panel.css`, `panel.js` | panel page |
| `src/web/editor.js`, `src/web/trains.js` | plan editor; list of trains and timetable editor |
| `src/web/journey.js` | form for sending a train to a track |
| `src/web/signals.js` | aspects on the panel, table of their commands in the plan editor |
| `src/web/drawings.js` | drawings of vehicles, the pictures of locomotives and wagons |
| `src/web/service.js` | choice of a drawing, speed, stopping and service of locomotives |
| `src/web/guide.js`, `src/web/chapters.js` | guide in the application; its chapters and steps |
| `src/web/lists.js` | tabs with switches, sensors, signals and lights; form of a light |
| `src/rules.rs`, `src/controller/rules.rs`, `src/web/rules.js` | rules of the user: what they are, carrying them out, their tab and form |
| `src/controller/coupling.rs` | several locomotives in one train |
| `src/controller/wagons.rs`, `src/web/wagons.js` | wagons with a decoder: their functions, rows and form |
| `src/web/intro.js` | the logo after the start of the program |
| `src/web/sounds.js` | sounds of the panel |
| `src/turntables.rs`, `src/controller/turntables.rs`, `src/web/turntables.js` | turntables and traversers: in the plan, moving the bridge, on the panel and in the editor |
| `src/controller/peers.rs` | search for another Hradlo at the same command station; the second one only watches |
| `src/web/panels.js` | tabs above the plan with its parts |
| `src/looks.rs`, `src/web/looks.css` | looks of the plan by real control panels; their colors and shapes, except the JOP |
| `src/web/ride.js` | train running along the edited timetable or journey |
| `src/web/clock.js`, `src/web/board.html` | model time in the header; departure board |
| `src/web/decoders.js`, `src/web/definitions.js` | settings of decoders; pages of their models |
| `src/web/zoom.js` | zoom of the plan |
| `src/web/sizes.js` | dragging of the gaps between the parts under the plan |
| `src/simulator.rs` | simulated command station, decoders and trains running on the tracks of the plan |
| `src/sim_modules.rs` | simulated modules for switches and signals on the programming track |
| `src/overview.rs` | terminal output |
| `tools/build_app.sh`, `build_dmg.sh`, `build_linux.sh`, `build_windows.sh`, `windows_setup.iss` | packages for the three systems |
| `tools/build_website.sh`, `tools/promo/record.mjs`, `tools/promo/guide.mjs` | the website, its promo and the pictures of the guide |
| `tools/export_decoders.py` | makes the catalogue of decoders |

In `src/example.json`, a text such as `"South|Jih|Süd"` contains the English, Czech and German
version.

## Website

[mdBook](https://rust-lang.github.io/mdBook/) makes the website
<https://hradlo-app.github.io/hradlo/> from the folder `docs`. The guide is in English (`docs`),
Czech (`docs/cs`) and German (`docs/de`). The files have the same names in all three folders. The
first pages are `index.html` in each folder. Their style is in `docs/theme/home.css`.

To add a page, add it in all three languages and in each `SUMMARY.md`. This file is the menu.
`tests/website.rs` checks this.

The texts follow the rules of Simplified Technical English (ASD-STE100). The Czech and German texts
follow the same principles. An instruction has a maximum of 20 words. Other sentences have a maximum
of 25 words. `tests/website.rs` checks the length of the sentences.

To see the website before you publish it:

    tools/build_website.sh
    python3 -m http.server -d target/book

Scripts record the promo and the pictures in the simulator. If the panel changes, make them again:

    cargo build
    PLAYWRIGHT=path/to/playwright-core node tools/promo/record.mjs en
    PLAYWRIGHT=path/to/playwright-core node tools/promo/guide.mjs

After each push to `main` that changes `docs`, `.github/workflows/docs.yml` publishes the website.

## Builds on GitHub

`.github/workflows/build.yml` runs after each push to `main` that changes more than the
documentation. To start it by hand, click "Run workflow" on the page
[Actions](https://github.com/hradlo-app/hradlo/actions). It does these steps on Windows, macOS and Linux
(x86-64 and ARM):

1. It runs the tests.
2. It builds the packages with `tools/build_linux.sh`, `tools/build_windows.sh` and
   `tools/build_dmg.sh`.
3. It updates an older version with these packages.

The packages are at the bottom of the page of the run. GitHub keeps them for 14 days.

To release a version:

1. Change `version` in `Cargo.toml`.
2. Describe the release in `release_notes/VERSION.md`.
3. Commit both files and push them to `main`.
4. Push a tag with the same number:

       git tag v0.2.0 && git push origin v0.2.0

The packages then appear in the releases. Installed applications offer the new version. Updates find
the packages by their names, see `PACKAGE` in `src/updates.rs`.
