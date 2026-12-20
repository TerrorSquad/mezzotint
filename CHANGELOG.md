# Changelog

## [0.16.0](https://github.com/TerrorSquad/mezzotint/compare/v0.15.0...v0.16.0) (2026-12-20)


### Features

* **downloads:** 30 pages a minute from each site and slowing down on refusal by default; saved settings stay as they are ([0bc02d4](https://github.com/TerrorSquad/mezzotint/commit/0bc02d4e8d8ffd03d153ed3c53f3df34a4c2871c))
* **downloads:** a first download's pictures start while its later pages are still read; Find's Download as found queues new galleries as they show ([9d44314](https://github.com/TerrorSquad/mezzotint/commit/9d4431496ee659b7fbbd538332d66286985ca4e2))
* **duplicates:** the pairs settled before can be listed again, and each choice undone ([ee39b3b](https://github.com/TerrorSquad/mezzotint/commit/ee39b3b22df0eed62d38c2e5fa278ad36f060dea))
* **library:** rename or delete a tag everywhere, its tag group included, with one undo; a gallery's cover and picture order go back to the automatic ones ([ee39b3b](https://github.com/TerrorSquad/mezzotint/commit/ee39b3b22df0eed62d38c2e5fa278ad36f060dea))
* **log:** Clear log empties the session's log and a job's own ([0bc02d4](https://github.com/TerrorSquad/mezzotint/commit/0bc02d4e8d8ffd03d153ed3c53f3df34a4c2871c))
* **settings:** turn rebuild files off, remove the downloaded search and face models, and forget the pictures saved before ([ee39b3b](https://github.com/TerrorSquad/mezzotint/commit/ee39b3b22df0eed62d38c2e5fa278ad36f060dea))
* **sites:** delete a definition of your own, and clear how each site's downloads went ([ee39b3b](https://github.com/TerrorSquad/mezzotint/commit/ee39b3b22df0eed62d38c2e5fa278ad36f060dea))
* **sites:** IIIF manifests and Omeka S items and item sets are known by themselves ([0bc02d4](https://github.com/TerrorSquad/mezzotint/commit/0bc02d4e8d8ffd03d153ed3c53f3df34a4c2871c))


### Bug Fixes

* **library:** a gallery or picture deleted for good takes its thumbnails with it, and each purge clears those left by earlier deletions ([0bc02d4](https://github.com/TerrorSquad/mezzotint/commit/0bc02d4e8d8ffd03d153ed3c53f3df34a4c2871c))

## [0.15.0](https://github.com/TerrorSquad/mezzotint/compare/v0.14.0...v0.15.0) (2026-12-19)


### Features

* **app:** on Linux the window's own title bar, the ☰ menu at its start, as Zed has it ([52b82bf](https://github.com/TerrorSquad/mezzotint/commit/52b82bfecd9f579e68326718252f0d0095619c6a))
* **downloads:** TLS on aws-lc-rs with the post-quantum key exchange first (X25519MLKEM768) ([c611088](https://github.com/TerrorSquad/mezzotint/commit/c611088ef454361ecb19201213f96400f07bcad5))


### Bug Fixes

* **app:** Duplicates' four choices outlined, Find again quiet beside them ([56cd03e](https://github.com/TerrorSquad/mezzotint/commit/56cd03e9dea98dd9673fb5564aa20648ce2cee5f))
* **appimage:** libxkbcommon, libxkbcommon-x11 and libxcb-xkb come inside, found through the program's RUNPATH, so it starts where libxkbcommon-x11 isn't installed (the AppImage catalog's test system) ([5960094](https://github.com/TerrorSquad/mezzotint/commit/59600940ace97ef0cc441c3e50183c7a63aedcc2))
* **app:** Needs attention carries one warning icon under a heading when several things need you ([89c6bba](https://github.com/TerrorSquad/mezzotint/commit/89c6bba283cecc8fd023141eacd8238a849a6508))
* **import:** pictures written in their order, so save times (Newest first) follow the source; read-backs stay parallel (1.8 s to 1.3 s for 200 photos) ([b330591](https://github.com/TerrorSquad/mezzotint/commit/b330591ab294af95101292756143bd8d2ccbdb27))
* **tools:** size.sh reads the size with wc, so it runs on a Mac too ([829416e](https://github.com/TerrorSquad/mezzotint/commit/829416e55bc85a46ffa01a841e646d5976c97aac))


### Performance Improvements

* **convert:** a gallery's pictures sealed and read back on every core but one, placed and counted in order (383 s to 302 s on 51k); copies keep the originals' save times, so Newest first survives a conversion ([8a02ef3](https://github.com/TerrorSquad/mezzotint/commit/8a02ef3c8602ac4c95efe19c134d0ab25339bb79))
* **downloads:** a picture is hashed as it arrives, so the first More like this and Duplicates decode none of the downloaded ones ([700a725](https://github.com/TerrorSquad/mezzotint/commit/700a72577bf0c26431b23399f3f0138c1672fa4c))
* **import:** pictures made ready and written a batch at a time on every core but one, names reserved in order (1.8 s to 0.8 s for 200 photos) ([7e2ed67](https://github.com/TerrorSquad/mezzotint/commit/7e2ed6730a8c3d82cd3a77a685b9f2b72253d453))
* **looks:** More like this and Duplicates stat the pictures on every core and write no hashes when none are new (1.4 s to 0.15 s on 50k) ([062fade](https://github.com/TerrorSquad/mezzotint/commit/062fadea4667d677c44d980df7f7025ca7f21ef5))
* **verify:** every file read and checked on every core but one (1.8 s to 0.6 s on 51k) ([0d16b16](https://github.com/TerrorSquad/mezzotint/commit/0d16b1627dcb3b955339ae0ba5b123ed358558cf))

## [0.14.0](https://github.com/TerrorSquad/mezzotint/compare/v0.13.0...v0.14.0) (2026-12-18)


### Features

* **release:** a disk image for the Mac, the app beside Applications for one drag ([498bbc3](https://github.com/TerrorSquad/mezzotint/commit/498bbc30be9c011fda97ca8b1b1ea4f87e71ad73))
* **release:** one program ships; mezzotint-cli is the same program by that name (34 MB less) ([b554380](https://github.com/TerrorSquad/mezzotint/commit/b5543801360c793a6fdb99f2e27b4c9c9c94e364))


### Bug Fixes

* **app:** a gallery card's row counts both its gaps, so the title keeps its descenders ([acfdea9](https://github.com/TerrorSquad/mezzotint/commit/acfdea9f960666823a1fac276f6a0d2b7f352c39))
* **app:** Start over keeps its buttons in view, Show the files beside its total, key-check named for what it does ([04aea53](https://github.com/TerrorSquad/mezzotint/commit/04aea53a641d0b2670d7be87ebdcd50485387155))
* **app:** the empty Downloads' Paste addresses draws its outline ([6d6b9ff](https://github.com/TerrorSquad/mezzotint/commit/6d6b9ff64691bb9ee421095d3f9264e3aaa1fe48))
* **release:** build the Mac app with the dist profile, fat LTO and stripped (131 MB to 75 MB) ([a023424](https://github.com/TerrorSquad/mezzotint/commit/a023424310a6a4dc7377057882f0c80d4c34daba))

## [0.13.0](https://github.com/TerrorSquad/mezzotint/compare/v0.12.0...v0.13.0) (2026-12-18)


### Features

* **app:** a unified title bar on macOS and a faint edge round pictures ([7b4d92c](https://github.com/TerrorSquad/mezzotint/commit/7b4d92cbba6095fb2e419493afee8cc55e6b3435))
* **app:** frosted sidebar, screen fades and the viewer opening out of its tile ([8ff9dcd](https://github.com/TerrorSquad/mezzotint/commit/8ff9dcd08e9514b7a0a093e28f6eb93e6a89eb06))
* **app:** polish pass: one look for sidebar labels, quiet counts, framed empty states, tabular figures, calmer download rows, a fading toast, lights centred on the bar ([a6d5163](https://github.com/TerrorSquad/mezzotint/commit/a6d51638c2d4500791c6c57199b35ffeb53e29bf))
* **site:** a Next steps band and a footer in columns, on every page ([809d5b6](https://github.com/TerrorSquad/mezzotint/commit/809d5b6f7a05495ede980c94bd3594813af13291))
* **site:** Apple-like landing page with motion ([c063445](https://github.com/TerrorSquad/mezzotint/commit/c0634452c422f4817e79e9fb42fb80ff461afb86))
* warmer motion, a unified macOS title bar, a polish pass and a richer site ([bf5438c](https://github.com/TerrorSquad/mezzotint/commit/bf5438c4bad5dce7df200b6e593bf8dde24abc31))


### Bug Fixes

* **app:** the merge picker's rows line up with its search, and it has Cancel; one named cover corner ([eb32224](https://github.com/TerrorSquad/mezzotint/commit/eb32224dd4d8c8c3fa1bf92d6117cc333ac0cbb9))
* **deps:** wasmtime 51.0.2 (RUSTSEC-2026-0691, -0692, -0693); rebuild the plugin fixtures and examples ([d31b4ba](https://github.com/TerrorSquad/mezzotint/commit/d31b4ba6c442b606187180807762ef4b69bce615))

## [0.12.0](https://github.com/TerrorSquad/mezzotint/compare/v0.11.0...v0.12.0) (2026-12-15)


### Features

* **app:** Open with offers Mezzotint for pictures and hands a picture file to the window ([2a5bfa2](https://github.com/TerrorSquad/mezzotint/commit/2a5bfa214e3e9e71516b9052471902048de2fcbb))
* **app:** Report this site… on a failed download, a preview that opens a filled-in GitHub issue with every address replaced ([b74ad6b](https://github.com/TerrorSquad/mezzotint/commit/b74ad6b47e0714e6c26a00f62de19a8fb6c266d0))
* **app:** the browser extension's native host, and Connect browsers in install and Settings › Desktop ([76ea8df](https://github.com/TerrorSquad/mezzotint/commit/76ea8dfd43b27db83ae6b8acac79719244621189))
* **app:** the plain viewer shows a picture opened from the file manager, with Import this folder ([573199a](https://github.com/TerrorSquad/mezzotint/commit/573199abb453e5884c7b914621e39b10d9aa3ccb))
* **core:** ADR 0042 and the XMP, Hydrus, gallery-dl and Eagle sidecar readers ([ccb998d](https://github.com/TerrorSquad/mezzotint/commit/ccb998df1366ff5a1f272e7f4b35a3018f352f2e))
* **core:** folder exports write XMP sidecars, with a checkbox in the Export dialog ([0b811ef](https://github.com/TerrorSquad/mezzotint/commit/0b811ef3fa8cd8a348de3bd618501db59862a720))
* **core:** Import reads sidecars and Eagle libraries, and brings their tags, ratings and notes ([412b652](https://github.com/TerrorSquad/mezzotint/commit/412b652ba995198e98c84da34b2ebe89a88b88b9))
* **extension:** the browser extension for Firefox and Chrome, its packing task and its guide page ([e49937f](https://github.com/TerrorSquad/mezzotint/commit/e49937faebb5be5bb23b8ae540c31eb3364a347e))
* M48 Ways in — imports with tags, XMP sidecars, Open with, the browser extension, Report this site ([02c29c4](https://github.com/TerrorSquad/mezzotint/commit/02c29c4397576a603aaac250f788760a9d5306a8))


### Bug Fixes

* **app:** a narrowing view closes Report this site…'s preview, the row's tooltip comes from the registry, and the issue form's steps label names no address ([c6507c0](https://github.com/TerrorSquad/mezzotint/commit/c6507c07abd9d2adf3658494327541cb02d489ce))
* **app:** Import this folder over a marked pass keeps the plain viewer, and the viewer stops a slideshow under it ([127e7c4](https://github.com/TerrorSquad/mezzotint/commit/127e7c4ab15624399b5285a1d652a30d62b3d093))
* **app:** no doubled name in the report's version, the report keeps the keyboard after the plain viewer, browser steps never stop an install, and a picture with addresses tested ([647391b](https://github.com/TerrorSquad/mezzotint/commit/647391ba43a587d91a69e671a6c53686b2a36351))
* **app:** the AppImage's own entry offers Open with for the same pictures as the installed one ([bd19bdc](https://github.com/TerrorSquad/mezzotint/commit/bd19bdcc2dbf6d8e269b960bea2c5c7330265531))
* **app:** the browser row names the browsers connected, and the host counts every dropped picture ([df61e29](https://github.com/TerrorSquad/mezzotint/commit/df61e29f367f63167f97f27a8fd0bd225d474795))
* **core:** Import counts only carried tags and ratings, says what it skipped, and rechecks Eagle's images folder ([27c135d](https://github.com/TerrorSquad/mezzotint/commit/27c135de2b4d8b4d042da86a1f5ee4f1dfefb35c))
* **export:** XMP source is the picture's page only, and the export's label and warning say the addresses go too ([1c894e5](https://github.com/TerrorSquad/mezzotint/commit/1c894e5d127b5a91291bc9db3cfee1cd8333ddc1))
* **extension:** no badge when nothing was sent, and the outcome of every answer under test ([ee4b6e7](https://github.com/TerrorSquad/mezzotint/commit/ee4b6e77caac51c5a62f52e873876220af52334f))

## [0.11.0](https://github.com/TerrorSquad/mezzotint/compare/v0.10.0...v0.11.0) (2026-12-14)


### Features

* **app:** compare what you picked, side by side and zoomed together ([f38ba8b](https://github.com/TerrorSquad/mezzotint/commit/f38ba8be34b7a2442995822eb535f78d7c9583c5))
* **app:** New pictures, what arrived and isn't opened yet ([8f5cc9a](https://github.com/TerrorSquad/mezzotint/commit/8f5cc9a7e4f58fbdeb3b40b621f15bff1ecd85f5))
* **duplicates:** keeping one brings the other's tags, rating and star ([980fc30](https://github.com/TerrorSquad/mezzotint/commit/980fc30dd9577c7c816836a1ed81b2cf47bf4de7))
* M47 sort what arrives ([30c8108](https://github.com/TerrorSquad/mezzotint/commit/30c8108d6fd3910de222d1c153b97505d6f84f9d))
* **viewer:** go through pictures one by one, applied as one change ([80da1aa](https://github.com/TerrorSquad/mezzotint/commit/80da1aaf7f24be57c5512ea1481e5884226fa58e))
* **watching:** a watched folder queues at most 20 galleries a check, and Watching sums itself up ([20c7487](https://github.com/TerrorSquad/mezzotint/commit/20c7487804fafac5a878fca9cd5ec84b4c934800))


### Bug Fixes

* **app:** a pass keeps every decision until Apply, and the survey is an overlay ([1af794d](https://github.com/TerrorSquad/mezzotint/commit/1af794dc635791458491ad4d740694b56cded839))
* **app:** New pictures marks only what shows, its count goes at the panic key ([0090ec4](https://github.com/TerrorSquad/mezzotint/commit/0090ec4e7c4a2c6f44aab60faa5f8c2701e21f4a))
* **app:** the survey never draws a decode made unhidden for a picture now hidden ([21f25c2](https://github.com/TerrorSquad/mezzotint/commit/21f25c28e2ba49123f34e45be6b5ac4b314b4c6a))
* **app:** Undo and Redo wait while a pass is up ([7fe6011](https://github.com/TerrorSquad/mezzotint/commit/7fe60117e88e3d9668be07c983ffce4f073f1b7d))
* **duplicates:** never carry marks that failed to read, re-read only the pair an edit touched ([c3ef073](https://github.com/TerrorSquad/mezzotint/commit/c3ef073cf8f7a39f6615d2683ece93fe55ae2ec9))
* **viewer:** a pass with a mark holds navigation, and its card takes the keyboard ([9f5b3ac](https://github.com/TerrorSquad/mezzotint/commit/9f5b3acd3ad27c5ce8517e39b972adafb61cd1c7))
* **viewer:** hold only the owner's moves behind a pass's card ([20e1c44](https://github.com/TerrorSquad/mezzotint/commit/20e1c446e93e1b24bdb1edfc127be0f279e042ef))
* **watching:** a check's write-back never puts back a gallery Fetch the rest queued ([59399fb](https://github.com/TerrorSquad/mezzotint/commit/59399fbdb2945e126af88f04059d602475272791))
* **watching:** queueing never takes held out, so galleries held meanwhile survive ([4b22553](https://github.com/TerrorSquad/mezzotint/commit/4b22553f671273bfa3dca239bf1b4a9542186865))

## [0.10.0](https://github.com/TerrorSquad/mezzotint/compare/v0.9.0...v0.10.0) (2026-12-14)


### Features

* **app:** a new library's sidebar grows with use ([95a31d8](https://github.com/TerrorSquad/mezzotint/commit/95a31d835c4f73ecb55c9dfd4826a9f0d8ad9261))
* **app:** Go back and Go forward step through the screens visited ([3b2b380](https://github.com/TerrorSquad/mezzotint/commit/3b2b3807a36682bdf6c018b2a841a59cfca281df))
* **app:** Home, a screen of what to look at next ([0f41128](https://github.com/TerrorSquad/mezzotint/commit/0f411284cf3625648ef09d4d0ef1b1248ef72305))
* **app:** try the recovery key, asked a week after a new key ([bc3ccab](https://github.com/TerrorSquad/mezzotint/commit/bc3ccab2f262214917bd52f6bcdc63f4d8abc126))
* **downloads:** name why a download failed, by cause, with one button ([2dac162](https://github.com/TerrorSquad/mezzotint/commit/2dac162841f240d7e5989f36cd9f63578d302453))
* **downloads:** Set up sign-in… opens a help card with Import cookies.txt…; rows say when a sign-in may have expired ([77c5fa0](https://github.com/TerrorSquad/mezzotint/commit/77c5fa0489d61df17c6c2ddc4229cb61689e892a))
* **import:** drop folders or pictures on the window, paste addresses or a picture on a grid ([981d856](https://github.com/TerrorSquad/mezzotint/commit/981d856e518789e1c8e8fce462141f5629969c25))
* M46 easier at first sight ([98cb1aa](https://github.com/TerrorSquad/mezzotint/commit/98cb1aadb7a3fef1c27a26b1cf0a8e0a6933cfb0))
* **viewer:** Opens at, Zoom when you move on and After a star or rating ([d3cf614](https://github.com/TerrorSquad/mezzotint/commit/d3cf614f5984ff261fea0b69b3bd7d99a9625247))
* **viewer:** Opens at, Zoom when you move on, After a star or rating ([ce872ad](https://github.com/TerrorSquad/mezzotint/commit/ce872ad9a31ef6b2cad693fb3fed510e3c506bd4))


### Bug Fixes

* **app:** "Couldn't …" reads changed, deleted, untagged and the rules' batch as the thing to do ([6c70a10](https://github.com/TerrorSquad/mezzotint/commit/6c70a1032ab285beb9c07d8f92bc8cbc6ef8dd60))
* **app:** About's Check now stays in its row; the status beside it wraps ([5c038dd](https://github.com/TerrorSquad/mezzotint/commit/5c038ddf00629d81f14bcbf0d7261d87c5f80173))
* **app:** cookies import and drops only reach the library still open and shown ([1bfc4e4](https://github.com/TerrorSquad/mezzotint/commit/1bfc4e4ce733c58638e9b7345afb8217fc420e28))
* **app:** every edit's label reads right in "Couldn't …" and "Undone: …" ([4888867](https://github.com/TerrorSquad/mezzotint/commit/488886757aac336e65798f71642e768be62e4f32))
* **app:** Go back waits under a tour, look results leave the trails when looks turn off; guide keys per platform ([f776a47](https://github.com/TerrorSquad/mezzotint/commit/f776a477b0905412c36da39b4c66c6c521ee0bb4))
* **app:** Home follows cleared history and late-read places, coalesces its builds ([04c726e](https://github.com/TerrorSquad/mezzotint/commit/04c726ec14e3b69c745def74afb6fd869ccdf387))
* **app:** one sidebar probe at a time, none under the cover; hidden galleries aren't a new library ([a5f9d4d](https://github.com/TerrorSquad/mezzotint/commit/a5f9d4d13a19d2d6cebc3e0a162caa8ad032108a))
* **app:** sign-in and bot check rows drop the old Retry note; the recovery check's answer in text colour ([8cc359a](https://github.com/TerrorSquad/mezzotint/commit/8cc359addd5059e4149a5189fa41ff200dacf561))
* **app:** trails, recovery check and QA fixes from the M46 review ([801ae4e](https://github.com/TerrorSquad/mezzotint/commit/801ae4ed0acf8971bf3cc7b2b01e7c2ac84e5c17))
* **downloads:** plain count words for slowed pictures; guide says what Retry all retries ([676f21a](https://github.com/TerrorSquad/mezzotint/commit/676f21aaadd1a572e2bc887e48bd430f91fca537))
* **import:** short undo words for drops, edit extras carried with the edit, newest plan wins ([3e6860a](https://github.com/TerrorSquad/mezzotint/commit/3e6860a4b4654c56e0690bc2ee97a2def5757320))
* **smoke:** the install smoke no longer expects the pre-M26 desktop entry to be tidied ([bd57197](https://github.com/TerrorSquad/mezzotint/commit/bd57197980c8faff24accb562fc798f3cffc0e16))
* **viewer:** a slideshow started from an open viewer plays at fit ([966d82b](https://github.com/TerrorSquad/mezzotint/commit/966d82bc868c22ea9a17de696a61d541c45f1345))

## [0.9.0](https://github.com/TerrorSquad/mezzotint/compare/v0.8.0...v0.9.0) (2026-12-12)


### Features

* **collage:** draw a collage ([40d077d](https://github.com/TerrorSquad/mezzotint/commit/40d077dc1a904be81a4dfa0df5e337d87a7b29c2))
* **collage:** make collages and make them again ([bb8de2e](https://github.com/TerrorSquad/mezzotint/commit/bb8de2e3a5c8ec314c3d69be4bdaf8786e0b7bf3))
* **collage:** make collages of a gallery's pictures ([735c915](https://github.com/TerrorSquad/mezzotint/commit/735c915619c9ea65e0d51a2cb10f56575c5d05f2))
* **collage:** seeded layouts ([13cfafe](https://github.com/TerrorSquad/mezzotint/commit/13cfafeb92c8fa2576a51abe04ebfccd011917ec))
* **collage:** the collage edit, its recipe and the rebuild file ([d7652c0](https://github.com/TerrorSquad/mezzotint/commit/d7652c0b57a317c12240c288caf2a6b0ef805375))
* **collage:** the Make collages dialog ([b482d15](https://github.com/TerrorSquad/mezzotint/commit/b482d152d4daf654f04b0afc693c67ba699bf7e7))
* **collage:** the recipe ([92b6cdf](https://github.com/TerrorSquad/mezzotint/commit/92b6cdf6ccedfd4d1690206012c6f32b003ce315))
* **look:** a warmer look by default, and a Flat look switch ([0f78441](https://github.com/TerrorSquad/mezzotint/commit/0f78441bbc48dddb570d9722b947b8e7384d4020))
* **overview:** Library overview, where the library came from ([79b3b9e](https://github.com/TerrorSquad/mezzotint/commit/79b3b9e56c5115702a8ba70229f046aecb9f5b0e))


### Bug Fixes

* **chrome:** a toolbar's count shows whole or not at all ([1969a4d](https://github.com/TerrorSquad/mezzotint/commit/1969a4ddaf5f5eef1defe84f0d44e9b8386d4bd9))
* **download:** a download removed mid-run stays Removed on the history ([5779b2d](https://github.com/TerrorSquad/mezzotint/commit/5779b2d18c32a60f20d6829df8e8cfd1943f3578))
* **look:** the focus line stands 3:1 apart from an off switch's track ([a79ab63](https://github.com/TerrorSquad/mezzotint/commit/a79ab63e6261e5a9d6e16703ddde1a62464e5325))


### Performance Improvements

* **looks:** tract's matrix maths on a small thread pool ([89797bf](https://github.com/TerrorSquad/mezzotint/commit/89797bfec97d834d5a0e36aacb396fb2e250c94f))

## [0.8.0](https://github.com/TerrorSquad/mezzotint/compare/v0.7.0...v0.8.0) (2026-12-12)


### Features

* **dialogs:** whole-library dialogs centred, every row shown, Verify in one word ([9a24377](https://github.com/TerrorSquad/mezzotint/commit/9a243773885044996987d1ef182395dc4f69e2eb))
* **grids:** play animations in grids and rotate gallery covers ([d35cc1d](https://github.com/TerrorSquad/mezzotint/commit/d35cc1dbc990267c1c2d64489c030978f5f5451e))
* **lock:** Locked gets Lost the key?, and Remember on this computer ([d3393c2](https://github.com/TerrorSquad/mezzotint/commit/d3393c26248d7c09d54fa9542da98171063c3d15))
* **nav:** Back and the current row on every sub-screen ([28ccfb8](https://github.com/TerrorSquad/mezzotint/commit/28ccfb8b6cb60c0c709383260696cda040d17964))
* **onboarding:** a welcome with the defaults, and first-time hints ([1fad8a9](https://github.com/TerrorSquad/mezzotint/commit/1fad8a9fcf213d8847c7da0c196176348b689c24))
* **sidebar:** Rules and Plugins get rows under Automate ([e0276d0](https://github.com/TerrorSquad/mezzotint/commit/e0276d099087dbd9e82108ef115e49d9d9111a5a))
* **sites:** Sites gets its own screen ([926d0c4](https://github.com/TerrorSquad/mezzotint/commit/926d0c4dcfb507da85a9b9ebb809b67d1da17fa4))


### Bug Fixes

* **downloads:** name the browser button and the paused state plainly ([7aee21e](https://github.com/TerrorSquad/mezzotint/commit/7aee21e46b2574cf9ccf172718de917f2bb967c1))
* **onboarding:** no welcome over the viewer ([db027d9](https://github.com/TerrorSquad/mezzotint/commit/db027d98ec46b939819459571ef6811bd28e21a7))
* **settings:** pages hold what their names promise ([746151e](https://github.com/TerrorSquad/mezzotint/commit/746151e14dff0509e95696e668c8282b8edea9af))
* **smart:** a smart folder's parts are conditions, so Rules means only the automation ([716828a](https://github.com/TerrorSquad/mezzotint/commit/716828ada1897283910e49fc775b5d673f730ce4))
* **ui:** one treatment for a row's actions, and primary only for a default commit ([65d040a](https://github.com/TerrorSquad/mezzotint/commit/65d040a8f5d4b84d9dacefeb4d9c5fc33d96d3c8))
* **viewer:** Play is the one word for a slideshow, and a gallery's Play is an outline button ([3ee56b5](https://github.com/TerrorSquad/mezzotint/commit/3ee56b5c46449d96907d5f626d508b53065bdd2c))

## [0.7.0](https://github.com/TerrorSquad/mezzotint/compare/v0.6.0...v0.7.0) (2026-12-11)


### Features

* **app:** star a gallery from its card, its menus and S; Starred lists galleries first ([6fc3b1d](https://github.com/TerrorSquad/mezzotint/commit/6fc3b1dc05eb17cb4a300d04bab2a2423b59f776))
* blur faces while browsing (M44) ([a6a60ad](https://github.com/TerrorSquad/mezzotint/commit/a6a60ad3dc97d1a37c3834ca09ccb774f7335fb4))
* **core:** a gallery's star in labels.json, Edit::GalleryStars and starred:yes ([1a61eb8](https://github.com/TerrorSquad/mezzotint/commit/1a61eb88e2cae689ca95f0e69b978a5538b85f04))
* **downloads:** open and copy any address a row shows; remove a Read before row ([f34cc02](https://github.com/TerrorSquad/mezzotint/commit/f34cc026af21d4efa3acf3c7b6b25c2801d7e781))
* **downloads:** the engine's speed limit can be read back ([f83a783](https://github.com/TerrorSquad/mezzotint/commit/f83a78392f51cc1b00bb53d126e30fb51f42890c))
* **duplicates:** the bigger-picture batch over every near pair in the library ([8ae4e9e](https://github.com/TerrorSquad/mezzotint/commit/8ae4e9e5d25b9e8302b218a83d5f6fd6184e24b0))
* **faces:** blur a gallery's faces from its menu, and by hand in the viewer ([4e1e782](https://github.com/TerrorSquad/mezzotint/commit/4e1e78261f937ede6e253a635e232e5e3108fd52))
* **faces:** every decode of a blurred gallery's picture hides its faces ([ef6207e](https://github.com/TerrorSquad/mezzotint/commit/ef6207ee76228c368b39b56f11e286c73d100b94))
* **faces:** face-blur.json, which galleries are blurred and where their faces are ([2eff169](https://github.com/TerrorSquad/mezzotint/commit/2eff169af19821553b6222155cde88993d587d63))
* **faces:** YOLOv11l-face finder and head outlines, hidden by blur or pixelate ([64db45e](https://github.com/TerrorSquad/mezzotint/commit/64db45ed284a90cd5c3b472189b22e7cc29f4e62))
* **find:** read a folder read before without reading it, and keep 60 finished reads ([fc991a7](https://github.com/TerrorSquad/mezzotint/commit/fc991a7ed12ac4eecefa93d29465e7b818ba3226))
* **find:** the Find screen, in place of the panel beside the downloads ([c6c9462](https://github.com/TerrorSquad/mezzotint/commit/c6c9462c8329ac5f3c79daa997574e1078f9fe05))
* **find:** the Find screen's session model, pure ([0689fdf](https://github.com/TerrorSquad/mezzotint/commit/0689fdfbb6c0fed152bd4f8d66ae0c29a30b18a7))
* open and copy addresses, forget expired cookies, remove a Read before row ([4d59b83](https://github.com/TerrorSquad/mezzotint/commit/4d59b833d449bdf0d2d8f96115bbeb0aec4b3644))
* **settings:** Reset to defaults on each page that holds preferences ([3df3fe8](https://github.com/TerrorSquad/mezzotint/commit/3df3fe87c46a43e4515eab69f812e1e14127966a))
* **settings:** Reset to defaults on each page that holds preferences ([b7efa9f](https://github.com/TerrorSquad/mezzotint/commit/b7efa9faaa71c3501a6ea37ea8bdba2a8c9124cb))
* **sign-ins:** forget all expired cookies at once ([59881a2](https://github.com/TerrorSquad/mezzotint/commit/59881a238650e0a2b6f88d7ab2c6a675a58912a5))
* star a gallery; date the metainfo's release on the release PR ([f3a690f](https://github.com/TerrorSquad/mezzotint/commit/f3a690f05e0df416b5c123b878f9208e5e2a4988))
* the Find screen, deciding gallery by gallery across many folders (M45) ([0e6f387](https://github.com/TerrorSquad/mezzotint/commit/0e6f38742b52890225582fcdc82048534d857dad))


### Bug Fixes

* a gallery never shows its generated folder name; every download gets a title ([c9eb7cc](https://github.com/TerrorSquad/mezzotint/commit/c9eb7cc4adb604838693074e37b55a6293dc4d13))
* **download:** give every downloaded gallery a title ([1d900b0](https://github.com/TerrorSquad/mezzotint/commit/1d900b026ea97d66a3a305fbb23573e06237d986))
* **duplicates:** Keep all the bigger ones counts every pair at the chosen likeness ([fe75c2b](https://github.com/TerrorSquad/mezzotint/commit/fe75c2b39b6eea998187762fbc214b6e578b80ce))
* **duplicates:** Keep all the bigger ones counts every pair at the chosen likeness ([44831d4](https://github.com/TerrorSquad/mezzotint/commit/44831d44b4b95c606fdac8677a414c5d7e9ceb1c))
* **faces:** the style reads blur by default, and Blur faces' help opens a guide page there is ([281452b](https://github.com/TerrorSquad/mezzotint/commit/281452b1eb7a1b13affdae1fb84dc548a59430d2))
* **find:** untitled rows read their address' name; shorter word hint; screens update approves small real changes ([e60f192](https://github.com/TerrorSquad/mezzotint/commit/e60f192e5f969a1c5caa1ac75667b7157fcc2897))
* **gallery:** never show a made-up folder id as a gallery's name ([6d1d956](https://github.com/TerrorSquad/mezzotint/commit/6d1d9568e0244e3d97cd009d879421687b38d28a))
* **packaging:** 0.6.0's release date in the metainfo is the changelog's ([c68221f](https://github.com/TerrorSquad/mezzotint/commit/c68221f6e9fcfb694b3557e9a2ea28a12b5f9c7b))
* **qa:** Surprise me draws from a sequence a seeded walk replays; address actions need a row ([265bac7](https://github.com/TerrorSquad/mezzotint/commit/265bac75db2cd0885025fd2ee147d2db7bd2bf96))

## [0.6.0](https://github.com/TerrorSquad/mezzotint/compare/v0.5.0...v0.6.0) (2026-12-11)


### Features

* **app:** Help opens the guide on the site, and an update card replaces What's new ([e286485](https://github.com/TerrorSquad/mezzotint/commit/e286485391aa4dce1089a671f8a2fd59a55ce1b6))
* **duplicates:** Keep both is remembered, the bigger on the left, Find again, Keep all the bigger ones… ([30242f1](https://github.com/TerrorSquad/mezzotint/commit/30242f190ab8cfbe02ab73014b47f2d212ab51e5))
* Go to gallery; Duplicates remember Keep both, bigger on the left, Find again, Keep all the bigger ones (M43) ([0f20c1c](https://github.com/TerrorSquad/mezzotint/commit/0f20c1c60d08e9206d30d6d50fc270f4f1e9226e))
* **help:** the guide and What's new move to the site; an update card in the app (M41) ([45d76fb](https://github.com/TerrorSquad/mezzotint/commit/45d76fb587c36590dd042cd9f238b3b57db67399))
* **paths:** tell a moved library from an unplugged drive ([677f1e6](https://github.com/TerrorSquad/mezzotint/commit/677f1e6529242243b780a236d8ffdcb32088fc3f))
* **pictures:** Go to gallery from Starred, searches, mixes, the viewer and Duplicates ([b0b6184](https://github.com/TerrorSquad/mezzotint/commit/b0b61848c038c0ca13fff241d578527410c8c131))
* **recents:** remember the libraries opened, beside the data folder ([3d044fd](https://github.com/TerrorSquad/mezzotint/commit/3d044fd286416493f0ec9f6c2cf76c253fd89866))
* **start:** one start screen: honest when the library moved, Find it…, recent libraries (M42) ([ca19da7](https://github.com/TerrorSquad/mezzotint/commit/ca19da7e9a3e59f6804d773d7abad767a08e8c9a))
* **start:** one start screen: missing, Find it…, recent libraries ([3e3ba9d](https://github.com/TerrorSquad/mezzotint/commit/3e3ba9d8333cb71499263587e5890651fec9780a))


### Bug Fixes

* **app:** each ? on a screen has its own id, and a test holds ids unique per frame ([34d842b](https://github.com/TerrorSquad/mezzotint/commit/34d842b2cfa6847095f349ca53a4c03e97c97c60))
* **app:** Locked answers a forgotten passphrase in place, pointing at the recovery key ([995709d](https://github.com/TerrorSquad/mezzotint/commit/995709d279a0406578f5276b1c9ea9f8710b2192))
* **collections:** New collection over the viewer brings the sidebar back beside it ([8522bc6](https://github.com/TerrorSquad/mezzotint/commit/8522bc6890e5d6f35b982e0c077d61eba4b4c2ce))
* **download:** the log calls a near copy skipped Similar, not already in the library ([7c372e2](https://github.com/TerrorSquad/mezzotint/commit/7c372e2101f307719074f673a076442da980b748))
* **duplicates:** the capped list's notice names Find again, the button's label ([ba298c6](https://github.com/TerrorSquad/mezzotint/commit/ba298c636f75e6aae9c105e26217bdb52575d899))
* **privacy:** the quick-hide cover shows the clock and nothing else ([46a3cff](https://github.com/TerrorSquad/mezzotint/commit/46a3cff543eb3acf0cc99634000dfa789051604f))
* **qa:** the Place names Keep all the bigger ones' question ([f2e1ce9](https://github.com/TerrorSquad/mezzotint/commit/f2e1ce9812e314eb0f17e3f3c14b7c265d80a34e))
* **sidebar:** the foot's controls in rows that fit the narrowest sidebar ([e3c74bb](https://github.com/TerrorSquad/mezzotint/commit/e3c74bbcd059fe878ab9d414d391d515e51c6da8))
* **start:** look at the recent libraries' folders off the UI thread ([0618873](https://github.com/TerrorSquad/mezzotint/commit/06188739a6093325335808a337603459930d9946))
* **start:** the panel wide enough for Rebuild from a file… in the CI font; approve the start screen ([f9e3f11](https://github.com/TerrorSquad/mezzotint/commit/f9e3f116cab9b4c69203b3b784184af7c5b4afcc))
* the sidebar's foot fits, with bigger buttons; the quick-hide cover shows no hint ([8e3f74b](https://github.com/TerrorSquad/mezzotint/commit/8e3f74b67972548ac6dec7e988e8919d9c0c9f99))

## [0.5.0](https://github.com/TerrorSquad/mezzotint/compare/v0.4.0...v0.5.0) (2026-12-10)


### Features

* **download:** the engine's settings in prefs.json downloads ([de7ff8f](https://github.com/TerrorSquad/mezzotint/commit/de7ff8fea18ce9aa7779ea0b6b89fd6ba69e3fe8))
* **history,log:** a sealed History of every address worked with, and a Log of what each download did (M40) ([6e62126](https://github.com/TerrorSquad/mezzotint/commit/6e6212684336ddb2c5edd89e5eb77710ddb57e6d))
* **history:** offer Open only while the gallery is in the library ([d57b8e1](https://github.com/TerrorSquad/mezzotint/commit/d57b8e1a1cb218aefeccaa8e6d0d5b9584330fdd))
* **history:** record every address worked with, sealed, as the engine works it ([19ea49c](https://github.com/TerrorSquad/mezzotint/commit/19ea49c6f8fc9c8c9212f227bf377ebf1ebf6745))
* **history:** the History screen, from the Downloads toolbar ([3b1dd5d](https://github.com/TerrorSquad/mezzotint/commit/3b1dd5dd2f9aea5b6dd48141ade23858138d31a4))
* **log:** listing reads and a watched listing's checks record their steps ([4f28373](https://github.com/TerrorSquad/mezzotint/commit/4f28373b846704dd05c91f2465131a0e2a0d9ed5))
* **log:** record each download's and Find read's steps ([8630ad3](https://github.com/TerrorSquad/mezzotint/commit/8630ad3fed8fad7d8f76d9b0cfe78f1ac55fef06))
* **log:** the Log screen, Show log on a download, Copy for a bug report ([b2eabc6](https://github.com/TerrorSquad/mezzotint/commit/b2eabc6fe196a505828b634fe040367e471a8598))
* **settings:** Pace, Saving, Ask first, Retries and Found galleries on Downloads ([36d00fa](https://github.com/TerrorSquad/mezzotint/commit/36d00fa694a47bff73ac03ab9b30d33c3c584f37))
* **settings:** the engine's download settings on Settings › Downloads; macOS on Apple silicon only; docs ([abe14f7](https://github.com/TerrorSquad/mezzotint/commit/abe14f7c5d6fb25ece19adedd336f63df9cf46c1))

## [0.4.0](https://github.com/TerrorSquad/mezzotint/compare/v0.3.0...v0.4.0) (2026-12-10)


### ⚠ BREAKING CHANGES

* **library:** a library made by an earlier version doesn't open.

### Features

* **downloads:** Needs attention strip, Retry all and the sidebar's problems badge ([88973f4](https://github.com/TerrorSquad/mezzotint/commit/88973f4b71aeccde9a1dc3afa040ccfaebbbc0c0))
* **downloads:** Retry all in the engine, leaving downloads held by a site's check ([fac8adc](https://github.com/TerrorSquad/mezzotint/commit/fac8adc8c5c3d877c0d9822734f936c5d328fe3f))
* **downloads:** Smallest picture, checked before the download ([8bddbb4](https://github.com/TerrorSquad/mezzotint/commit/8bddbb477dc5f3ee3b3734eb31b9d5457b738e37))
* **find,downloads:** empty pages end a folder, a link shows its own galleries, Retry all, Needs attention, several folders at once (M39) ([0609606](https://github.com/TerrorSquad/mezzotint/commit/0609606d1343719a298f00365d98fbe6a9108500))
* **find:** several folders at once, a row each, their galleries ticked in one list and one Download ([b28c156](https://github.com/TerrorSquad/mezzotint/commit/b28c15612da9d5b391db2dda386e71a55dc19e2b))
* **library:** the encryption's labels are Mezzotint's own ([b2efbac](https://github.com/TerrorSquad/mezzotint/commit/b2efbac1d83c2ca5d78369af58bd69d8c7def6b1))
* **rebuild:** the rebuild dialog, its toast, Help and ADR 0031 count the unfinished downloads ([eed379d](https://github.com/TerrorSquad/mezzotint/commit/eed379dd8c39604bf65cb9de039984cf70d9b8e5))
* **rebuild:** the rebuild file lists unfinished downloads and a rebuild adds them again ([29b46de](https://github.com/TerrorSquad/mezzotint/commit/29b46de81e1f93113ad2db71d6fe8932675e73bf))
* **settings:** a Sign-ins page listing each site's cookies by count and expiry, with Import cookies.txt… and Forget ([bf39bb5](https://github.com/TerrorSquad/mezzotint/commit/bf39bb5d8f6ab0ea1efee51c661e79e9337f0611))
* **sign-ins:** import a cookies.txt into the jar, each cookie under its own site, and forget a site ([30c430c](https://github.com/TerrorSquad/mezzotint/commit/30c430c89e26f52021a8b7a128863fe857b4d9ef))
* **sign-ins:** Settings › Sign-ins with Import cookies.txt…, its Help topic; the rebuild file keeps unfinished downloads (M38) ([63b10c8](https://github.com/TerrorSquad/mezzotint/commit/63b10c8163aa87dc9f303e558d968344223ba8ca))


### Bug Fixes

* **downloads:** a wheel over a full addresses box scrolls only the box ([4ad5108](https://github.com/TerrorSquad/mezzotint/commit/4ad5108fb4338c6e839ee6f8cad92a0281197466))
* **downloads:** Needs attention counts a change that lands inside its second ([0fc5672](https://github.com/TerrorSquad/mezzotint/commit/0fc56728c25956bc95b49a77f2333e23cda2d769))
* **find:** a check's message is plain sentences, without brackets inside brackets ([cf63413](https://github.com/TerrorSquad/mezzotint/commit/cf63413be5f6936a29df597e3779ca25b44baa52))
* **find:** a folder is its whole path and every parameter but the paging ones ([1e959a8](https://github.com/TerrorSquad/mezzotint/commit/1e959a843841162dee3f304d08a17dd88f90662d))
* **find:** a folder's heading in the combined list puts its count first and cuts a long address ([3f3223f](https://github.com/TerrorSquad/mezzotint/commit/3f3223f178f0cab02c2c3379a86b0432b3cf3603))
* **find:** empty pages at a folder's end finish the read, not a check ([85c2dda](https://github.com/TerrorSquad/mezzotint/commit/85c2dda09e3edcf055fc35bf972e4400a10b0147))
* **help:** the Find topic says pictures, the copy lint's word ([f038c37](https://github.com/TerrorSquad/mezzotint/commit/f038c3754b7da192038a412cbc31d41fea1924d6))
* **sign-ins:** the jar makes its folder through fsio, and the fsio guard covers cookies.rs ([b38a4c8](https://github.com/TerrorSquad/mezzotint/commit/b38a4c8b47e91751f6876b94c419a9e3cdc0ad99))

## [0.3.0](https://github.com/TerrorSquad/mezzotint/compare/v0.2.0...v0.3.0) (2026-12-10)


### Features

* **app:** the rebuild file: Settings section, daily write, Open rebuild file… and Rebuild from a file… ([3c1d9da](https://github.com/TerrorSquad/mezzotint/commit/3c1d9dac9c612846a334d8f6711fe466f3c57413))
* **core:** the rebuild file: seal, write when changed, rebuild a library from it ([bc9eec2](https://github.com/TerrorSquad/mezzotint/commit/bc9eec236ab672a5da21b53ddaa964098780e8b0))
* **download:** Repair fetches recorded addresses with no picture yet ([5d4874a](https://github.com/TerrorSquad/mezzotint/commit/5d4874a94dd4d639e976d6f94ed8b9762d9daf63))
* **downloads:** pages and pictures a minute ([0769bda](https://github.com/TerrorSquad/mezzotint/commit/0769bda5764b0ad7297e96cb70bfa7c127ee6cab))
* **downloads:** pages and pictures a minute as a floor on each host's lanes ([08d6cc6](https://github.com/TerrorSquad/mezzotint/commit/08d6cc697efd9b8736b035dffff406613e3441b2))
* **download:** stop the downloads writing to given galleries, waiting for them to let go ([199c1d7](https://github.com/TerrorSquad/mezzotint/commit/199c1d7d363be8a6ba0b81864e1a84cfe6ff70d6))
* **duplicates:** a strip of pairs, choices on the toolbar ([1a11cb5](https://github.com/TerrorSquad/mezzotint/commit/1a11cb5db6c96ad7bb02ec5d4f725e5ed1b01a41))
* **duplicates:** a strip of pairs, choices on the toolbar, decided pairs keep their rows ([a0a84c7](https://github.com/TerrorSquad/mezzotint/commit/a0a84c717d82c6ec85b9df3d101bda27da73e7a5))
* **faces:** Blur faces (YuNet), a blurred copy beside the picture ([89c19c0](https://github.com/TerrorSquad/mezzotint/commit/89c19c0eaf7ec7e9a4ef52030144a501070ef938))
* **faces:** YuNet face finder and blur, pinned like CLIP's model; AddPictures can place a copy after its original ([a2471e2](https://github.com/TerrorSquad/mezzotint/commit/a2471e2e294198aaa4dccad601b26e3255bdaef5))
* **find:** a click anywhere on a found gallery's row ticks it ([4b7c6ff](https://github.com/TerrorSquad/mezzotint/commit/4b7c6ff02ca55bcc5ac8926ffac7c224f92578c7))
* **focus:** where the eye goes in a picture, libvips' attention ported ([e91496f](https://github.com/TerrorSquad/mezzotint/commit/e91496f6db52f532f41a4ebf3b0bed0d5f02b3c5))
* **looks:** fold Same colour and Similar colour into Find this colour ([f4c710f](https://github.com/TerrorSquad/mezzotint/commit/f4c710ffd2a8c191d2221a662e060ad20e7178b7))
* **places:** fold Surprise mix into Surprise me ([b090a4a](https://github.com/TerrorSquad/mezzotint/commit/b090a4a99a6d03025eb559c98051510cbef90342))
* **plugins:** hide the Directory tab while the directory is off ([263b039](https://github.com/TerrorSquad/mezzotint/commit/263b0396cf6080cfd430a3da87966fa873fbe4ba))
* **settings:** move Statistics to its own Settings page ([f2bb312](https://github.com/TerrorSquad/mezzotint/commit/f2bb3123b48e03347ae5a8af046ba0f4433026f1))
* **settings:** Pages a minute and Pictures a minute on Settings › Downloads ([0547823](https://github.com/TerrorSquad/mezzotint/commit/05478239d845e6b76afd64496fe3ff2a7cde88a4))
* **site:** download the AppImage in one click or three lines ([840b823](https://github.com/TerrorSquad/mezzotint/commit/840b8239a9f8f28a2c131bf0002993ca7c9ec165))
* **site:** download the AppImage in one click or three lines ([c759ae6](https://github.com/TerrorSquad/mezzotint/commit/c759ae62c59f55542718ae1b8824fa0f3754b632))
* **slideshow:** Ken Burns aims at each picture's focus ([4185aa7](https://github.com/TerrorSquad/mezzotint/commit/4185aa7d5079ce1fc5c93a4c02b0199763c62762))
* **slideshow:** Ken Burns aims at what stands out ([e4fae95](https://github.com/TerrorSquad/mezzotint/commit/e4fae9563aa8b0681589f106bdaccfa37d1243e0))
* **smart:** saved searches become smart folders ([121a80a](https://github.com/TerrorSquad/mezzotint/commit/121a80a5166bed95c9916da5c46bd6b5579f128a))
* **smart:** saved searches become smart folders ([3ba8c5f](https://github.com/TerrorSquad/mezzotint/commit/3ba8c5f013593536c815348f6ffa2770ce425279))
* the rebuild file (ADR 0031) ([2ba62b3](https://github.com/TerrorSquad/mezzotint/commit/2ba62b33e688cca9dd4db6b6bc5d25b881deaf00))
* **upscale:** Real-ESRGAN x4v3 from one pinned zip, tiled in tract on a few threads, held to the decode caps ([65e9a4c](https://github.com/TerrorSquad/mezzotint/commit/65e9a4c0f7a9096d26c376e29cc5ff3c766db4e5))
* **upscale:** Upscale… adds a sharper copy twice or four times as big ([8ab7ed3](https://github.com/TerrorSquad/mezzotint/commit/8ab7ed35981307dcf1315ebb611de5e66ef3d8cf))
* **viewer:** Blur faces adds a blurred copy beside the picture; the face model's row in Settings ([22f14aa](https://github.com/TerrorSquad/mezzotint/commit/22f14aa4cd18dd94f9c43cdd5251094be946406b))
* **viewer:** the bars fade by default, and a click on the picture hides or shows them ([644bc94](https://github.com/TerrorSquad/mezzotint/commit/644bc947e705d585a554031d018f60fff0fd5314))
* **viewer:** Upscale… adds a copy twice or four times as big beside the picture; the upscale model's row in Settings ([9eaa463](https://github.com/TerrorSquad/mezzotint/commit/9eaa46383206d07b36d0e29c304d3021857b01e9))


### Bug Fixes

* audit quick wins (reasons in menus, one Import, fewer settings) ([5ffc98b](https://github.com/TerrorSquad/mezzotint/commit/5ffc98bf8c56acec9c756f6c39e75de76223b9f8))
* **core:** a rebuild that fails part-way still reports what it made, with its undo ([a8b741e](https://github.com/TerrorSquad/mezzotint/commit/a8b741ec2f7c43e61ffbdf865e86e3369cabb48d))
* **core:** rebuild apply's length allowed, one step after another ([3ad1a0c](https://github.com/TerrorSquad/mezzotint/commit/3ad1a0c969b96a3e8812566cdce1df539c775b8e))
* **duplicates:** details under each picture, where you are on the toolbar, a clear current row ([2c633ab](https://github.com/TerrorSquad/mezzotint/commit/2c633ab1ed72a6e1ba8b3a4b428115dc7b8921a0))
* **first start:** Rebuild from a file… on its own row, the usual two together ([c494730](https://github.com/TerrorSquad/mezzotint/commit/c494730a02199c0dd670fa89cbe9326f43b82b07))
* **focus:** match libvips' attention exactly, resizes included, from the full-size decode ([afe7a27](https://github.com/TerrorSquad/mezzotint/commit/afe7a27298f7c860a756619c80284b8909ff3028))
* **galleries:** grey out Rename, Merge into… and Move to new gallery with the reason while a download writes ([4cef98b](https://github.com/TerrorSquad/mezzotint/commit/4cef98b9be09a01145028741910db51a4eb2cc14))
* **galleries:** list Import once in the More menu ([a6dd4f6](https://github.com/TerrorSquad/mezzotint/commit/a6dd4f6ff1379dea860e110591d5be5e74680d03))
* **galleries:** Move to Trash no longer greys out for a selection with a gallery downloading ([36efcaa](https://github.com/TerrorSquad/mezzotint/commit/36efcaaee5810c48397c43bc85dd3ec592d3cdcf))
* **rebuild:** the daily check redraws only when it has something to show ([5e35cee](https://github.com/TerrorSquad/mezzotint/commit/5e35ceeda9358c5541221bbd9f93914ed261c77b))
* **release:** Release Please bumps every crate's version in Cargo.lock ([07880f1](https://github.com/TerrorSquad/mezzotint/commit/07880f1c8e2378ab237f4f8652abcd2c6ad98552))
* **release:** Release Please bumps every crate's version in Cargo.lock ([94269c4](https://github.com/TerrorSquad/mezzotint/commit/94269c42171ad538941d00f72e32c658945208c3))
* **release:** the Mac build fixes a lagging lock's own crate versions instead of stopping ([150488a](https://github.com/TerrorSquad/mezzotint/commit/150488a1dc83c74a44b4313cd76583c5ebd64760))
* **release:** the Mac build fixes a lagging lock's own crate versions instead of stopping ([65bcf71](https://github.com/TerrorSquad/mezzotint/commit/65bcf716df57556a0bfe595f4c72a3114da63f45))
* **release:** the Mac script builds the CLI with its feature; the cask's rmdir names the kept stillroom folder ([525ad6c](https://github.com/TerrorSquad/mezzotint/commit/525ad6c628e57a86575eef3fb03c54e8246aaf6b))
* **release:** the Mac script builds the CLI with its feature; the cask's rmdir names the kept stillroom folder ([bd721b0](https://github.com/TerrorSquad/mezzotint/commit/bd721b0b7f587700cf945dad1af921fdd6d57de9))
* **release:** the Mac script passes the notes' rows to awk through the environment ([2eb1ab9](https://github.com/TerrorSquad/mezzotint/commit/2eb1ab9b2f26664ada2468e183b009ba4fb8946f))
* **release:** the Mac script passes the notes' rows to awk through the environment ([19f75d6](https://github.com/TerrorSquad/mezzotint/commit/19f75d6f17a9aac2666ae1808fa1573a84c8a8f9))
* **scrub:** a git@ address is allowed, not only the bare git@ ([#15](https://github.com/TerrorSquad/mezzotint/issues/15)) ([777e7bf](https://github.com/TerrorSquad/mezzotint/commit/777e7bf7bc66ee4b6fc7015c5079fac01fec13ea))
* **settings:** hide Lock after and the sleep switch for a plain library ([e4cba39](https://github.com/TerrorSquad/mezzotint/commit/e4cba3963e2a003f86fe4477d85b5c4df04b156a))
* **settings:** the Statistics page has its title like every page ([f0ff995](https://github.com/TerrorSquad/mezzotint/commit/f0ff99575f15d9f4c886f99bb99946b5201aeac4))
* small things from using it (Start over, Trash, Find rows, fading bars) ([75538f4](https://github.com/TerrorSquad/mezzotint/commit/75538f46688b55f7b65361bf58c7bc4c37439fa9))
* **smoke:** Collections clicks for the shorter sidebar ([3cd8de6](https://github.com/TerrorSquad/mezzotint/commit/3cd8de6087ce2246fdd03c7274bdb4734290a40d))
* **smoke:** the Collections clicks follow the shorter sidebar; drop the Ctrl+Z the search box took ([0b8e653](https://github.com/TerrorSquad/mezzotint/commit/0b8e653497e3c825863fed47f39d6d379ce8f936))
* **start-over:** the phrase field's hint follows the phrase asked for, shown in bold ([7a4c531](https://github.com/TerrorSquad/mezzotint/commit/7a4c5317affe7b6b7c1bbfa10f9e899e5b349562))
* **upscale:** progress and Stop over the viewer, a toast in full screen, and a slideshow stops an upscale ([e3cfb2c](https://github.com/TerrorSquad/mezzotint/commit/e3cfb2cb98c40607c5e787a600371349e862295b))
* **upscale:** zip's deflate on flate2's own backend, so png's zTXt and every other flate2 user keep theirs ([5300226](https://github.com/TerrorSquad/mezzotint/commit/530022606a5750e44e7ae090045c0bc7498064b3))
* **viewer:** draw small pictures through an edged copy, so their edges never sample the atlas beside them ([7ab8b1a](https://github.com/TerrorSquad/mezzotint/commit/7ab8b1ae1351696cb2f2bc976c1c4d014ae29bd9))

## [0.2.0](https://github.com/TerrorSquad/mezzotint/compare/v0.1.1...v0.2.0) (2026-12-09)


### Features

* Stillroom is now Mezzotint ([a75acbe](https://github.com/TerrorSquad/mezzotint/commit/a75acbe923ebdf6f54e4bdb78900d0796bcac8c1))

## [0.1.1](https://github.com/TerrorSquad/stillroom/compare/v0.1.0...v0.1.1) (2026-12-09)


### Bug Fixes

* Linux-only release builds with the pinned Rust; the first release's date is today ([a67cadd](https://github.com/TerrorSquad/stillroom/commit/a67caddcbdc12bec00d72545a917b91c0fe131db))
* **release:** the release builds use the Rust mise.toml pins, not the runner image's ([37e9474](https://github.com/TerrorSquad/stillroom/commit/37e94741e52056037774d6813be597f116e62a3a))
* the first release's date is the day it went out ([b58b91b](https://github.com/TerrorSquad/stillroom/commit/b58b91b82155a441c023a787c7ab7992c2bdc457))

## 0.1.0 (2026-12-09)


### Features

* Stillroom, a fast, private, native gallery app for your desktop ([0bf9133](https://github.com/TerrorSquad/stillroom/commit/0bf91333476891992bb43582c1c5b629c673669f))
