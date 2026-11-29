# PAO's built-in sounds

The sounds of the Audio page's built-in shelf ("Âm thanh có sẵn"),
compiled into the desktop app by `../build.rs`; `manifest.json` lists
them in the shelf's order, with each one's category, digest, source and
author. Every sound here is in the public domain or dedicated to it under
CC0 1.0 (https://creativecommons.org/publicdomain/zero/1.0/): anyone may
use, change and pass them on, for any purpose, without asking or naming
anyone. Nothing here comes from a service whose licence forbids passing
its files on as a collection.

## Where they came from

| Source | Author | Licence on the page | Sounds |
|---|---|---|---|
| https://opengameart.org/content/swish-bamboo-stick-weapon-swhoshes | qubodup | "License(s): CC0" | `whoosh-bamboo` |
| https://kenney.nl/assets/impact-sounds | Kenney | "License: Creative Commons CC0" | `impact-punch`, `impact-soft-thud`, `impact-wood` |
| https://kenney.nl/assets/sci-fi-sounds | Kenney | "License: Creative Commons CC0" | `impact-explosion-low` |
| https://opengameart.org/content/synthesized-explosion | qubodup | "License(s): CC0" | `impact-explosion` |
| https://opengameart.org/content/muffled-distant-explosion | NenadSimic | "License(s): CC0" | `impact-distant-boom` |
| https://opengameart.org/content/balloon-sounds | AntumDeluge | "License(s): CC0" | `pop-balloon` |
| https://opengameart.org/content/pop-sounds | cogitollc | "License(s): CC0" | `pop-snap` |
| https://opengameart.org/content/camera | themightyglider | "License(s): CC0" | `pop-camera` |
| https://kenney.nl/assets/ui-audio | Kenney | "License: Creative Commons CC0" | `pop-click` |
| https://opengameart.org/content/purchasing-sound-effect | Spring Spring | "License(s): CC0" | `ding-coins-jingle` |
| https://opengameart.org/content/coin-drop | Vinrax | "License(s): CC0" | `ding-coin-table` |
| https://opengameart.org/content/sack-of-gold | Amarikah | "License(s): CC0" | `ding-money-bag` |
| https://opengameart.org/content/bell-arpeggio-24 | cynicmusic | "License(s): CC0" | `ding-bell-soft` |
| https://opengameart.org/content/100-cc0-sfx | rubberduck | "License(s): CC0" | `fun-spring` |
| https://opengameart.org/content/win-jingle | Fupi | "License(s): CC0" | `fun-win` |
| https://opengameart.org/content/level-up-power-up-coin-get-13-sounds | wobbleboxx | "License(s): CC0" | `fun-level-up` |
| https://opengameart.org/content/amb-rain-loop-2 | Kresiek The Furry | "License(s): CC0" | `amb-rain` |
| https://opengameart.org/content/park-ambiences | Thimras | "License(s): CC0" | `amb-birds`, `amb-stream` |
| https://opengameart.org/content/happy-pop-electronic-collection | Holizna | "License(s): CC0" | `music-happy-dance`, `music-bouncing` |
| https://opengameart.org/content/funky-house | Of Far Different Nature | "License(s): CC0" | `music-funky-house` |
| https://opengameart.org/content/fever-stadium | MintoDog | "License(s): CC0" | `music-eurobeat` |
| https://opengameart.org/content/bravery-cheer | MintoDog | "License(s): CC0" | `music-uplifting` |
| https://opengameart.org/content/happy-lo-fi-lofi-collection | Holizna | "License(s): CC0" | `music-lofi-shoes` |
| https://opengameart.org/content/lofi-compilation | TAD | "License(s): CC0" | `music-lofi-tea` |
| https://opengameart.org/content/banana-track | skrjablin | "License(s): CC0" | `music-banana` |
| https://opengameart.org/content/happy-ukelele-island-surfing-theme | Tarush Singhal | "License(s): CC0" | `music-ukulele` |
| https://opengameart.org/content/just-you-and-me-guitar | Pro Sensory | "License(s): CC0" | `music-guitar` |

## Made for PAO

53 sounds were synthesized for PAO from noise, tones and simple
physical models - filtered noise swept through a band for the whooshes and
risers, decaying sine partials for the bells and dings, pitched drops for
the pops, shaped noise for wind and sea - and are dedicated to the public
domain under CC0 1.0. Their `source` and `author` in the manifest are
`PAO`:

`whoosh-fast-1`, `whoosh-fast-2`, `whoosh-slow-1`, `whoosh-slow-2`, `whoosh-air-1`, `whoosh-air-2`, `whoosh-deep-1`, `whoosh-deep-2`, `whoosh-double`, `whoosh-swipe`, `whoosh-spin`, `whoosh-reverse`, `whoosh-zoom`, `impact-boom-cinematic`, `impact-sub-drop`, `impact-hit-big`, `impact-braam`, `impact-thud-low`, `impact-reveal`, `riser-uplift-2s`, `riser-build-4s`, `riser-tension-3s`, `riser-reverse-cymbal`, `riser-drumroll`, `riser-sweep-1s`, `riser-epic-5s`, `riser-charge`, `pop-bubble-1`, `pop-bubble-2`, `pop-cork`, `pop-plop`, `pop-appear`, `pop-double`, `pop-bloop`, `pop-typing`, `ding-ting`, `ding-ting-ting`, `ding-success`, `ding-notify`, `ding-cha-ching`, `ding-coins-drop`, `ding-sparkle`, `ding-shop-bell`, `fun-boing`, `fun-slide-up`, `fun-slide-down`, `fun-sad-trombone`, `fun-rimshot`, `fun-zip`, `fun-tada`, `amb-wind`, `amb-ocean`, `amb-crickets`.

## How they were prepared

Every file was decoded to 48 kHz stereo, its silent head trimmed so a
sound placed at the playhead starts at once (with a few milliseconds of
fade-in) and its tail faded out. Effects are peak-normalised to about
-1 dBFS; ambiences are seamless loops of 24 to 28 seconds at about
-20 LUFS; music is cut to 70 to 100 seconds with a fade-out
and set to about -14 LUFS with true peaks under -1 dBTP. All are AAC at
128 kb/s in .m4a. Those edits are dedicated to the public domain as well.

To add a sound, put its file here, add its entry to `manifest.json` (its
`bytes`, `sha256` and the 64 `bars` of its envelope), and run
`cargo test -p concat-host sounds`; see docs/AUDIO_LIBRARY.md.
