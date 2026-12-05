# Session summary

Hand-off notes for agent work in this repository, so the next session starts from where the last one stopped instead
of cold. Keep it short: overwrite the "Latest session" section at the end of each session, in that session's last
commit; durable lessons belong in `.claude/memory/corrections.tsv`, figures and reasoning in
`docs/ARCHITECTURE-PERF.md`, not here.

Format: date, what was worked on, outcome, open follow-ups in the order to take them, gotchas for next time.

## Latest session

- 2026-12-05 (`xmem-improvements`, off `main` `1aeb9ed`, NOT yet pushed or merged): completed shader translation (`25,694` shaders, `56 s`), pipeline warm (**`99,329 / 99,329`** on `7797143ef0cb3839`, `456 s`, `+3` from `PS_VoxelizeVisiblity`), Measured Run #1 (`play-20261205-154305`, remote via Sunshine), offline root-cause isolation (`isa_probe` + log/source audit), and regression-fix pass; recorded in `docs/ARCHITECTURE-PERF.md`.
  - **Run #1 regressions & offline proof:** Run #1 regressed Walk/Drive `norm@9500` `26.64 / 29.61 → 28.84 / 33.91 ms`, `gpu_wait` `11.31 → 14.19 ms`, `preparing` `4.98 → 6.40 ms`, `made.lock` med `0.56 → 20.84 ms` (37×), `pool` `91 → 172` blocks (`+5.18 GiB` VRAM, free `6,754 → 1,494 MiB`), partial uploads `1,389 → 39,933` (29×), `list::thin` `50.29 → 59.39 ms`. Offline `isa_probe` (30 shaders / 86 stages, `MESA_SHADER_CACHE_DISABLE=true`, `VKD3D_CONFIG=no_disk_cache`) proved Commit 5 (`49fa1c3`, `victory-shader` + `vkd3d`) is a pure RDNA 3 win (`-4.81 %` insts, `-6.76 %` spilled SGPRs, `-1.69 %` VMEM, `0 %` occupancy change) — kept untouched so `7797143ef0cb3839` needs 0 s re-warm.
  - **Fixes committed:** removed `slotfree` + `view_pool_free` hook (`docs/tried/slotfree.patch`, which blew up the LIFO view pool and leaked `Spans`/`HostHeap::kept`, halving `base > 0` copies and causing the +5.18 GiB VRAM & 29× partial-upload churn); removed `Pool::take_unlocked` (`docs/tried/pool-take-unlocked.patch`, which caused concurrent `need_ahead` 64 MiB `CreateHeap` storms under `made.lock`); restored `sync_wait` (`0x420`) to `UAV_BARRIER` (keeping `sync_cache` no-op when `!builder_runs()`); updated `VICTORY_CORES=fast` in `placement.rs` to pass title affinity through untouched on uniform single-CCD CPUs while still binding heterogeneous CPUs to `better()`; made `typed_store` lock-free (`[AtomicU8; 160]`); added `query::OnList::touched` fast path; restored `1 ms` `queue/behind.rs` wait timeout.
  - **Offline verification (0 warnings):** `victory-core` **35/35**, `victory-game` **4/4**, `victory-hle` **174 / exact 5 known**, `victory-gpu` **385 / exact 6 known**, RX 7900 XT card test `pages_move_between_ram_and_card_with_their_bytes` **passed** (`14.71 s`).
  - **Open follow-ups (in order):** (1) Run Measured Run #2 on `xmem-improvements` (0 s warm on `7797143ef0cb3839`), verify all regressions recovered vs `play-20261205-042502` (and confirm whether `query.rs` `ResolveQueryData` has any residual RADV `gpu_wait` cost); fast-forward `main` and push `fork main` / `origin main:rdna2-3` after user approval; (2) bisect Stage B minor clothing glitch (`VICTORY_SSBO_VECTORIZE=0`); (3) ask user before pruning older `local/cache/pipelines/` folders (keep newest `7797143ef0cb3839`).
  - **Gotchas:** Do NOT touch `victory-shader`, `patches/vkd3d*`, or `patches/mesa*` unless intending a 10-min re-warm; `victory-gpu` now has **385** passing + exact 6 known (`victory-hle` 174 + known 5); remote game stop uses `systemctl --user stop um-play-*.scope`; **NEVER push to `origin/main`**.

- 2026-12-05 (`perf/vram-static-pools`, `b448675`, fast-forwarded onto `main`, pushed to `fork/main` and `origin/rdna2-3`): shipped VRAM Phase 3 — hybrid demand-promoted VRAM for write-combined UM pools (`1w` 2,199 MiB at 2 MiB huge-page chunks + `5w` 710 MiB at 64 KiB pages, `VICTORY_DEMAND_VRAM=0` restores static VRAM) plus `victory-sweep` CPU cleanup (`play-20261205-042502`, zero pipeline rebuild on `6cee4edfd12ca2c9`, `RADV_BUILD_ID` unchanged).
  - **Changes (`patches/mesa.patch` winsys-only + `radv_um.h`, `crates/victory-gpu/src/um/demand.rs`, `um/lazy.rs`, `um.rs`, `watch.rs`, `resource.rs`, `texture.rs`, `crates/victory-hle/src/modules/xmem.rs`, `README.md`):** 8 GiB big move aperture (`4096 × 2 MiB` slots), 2 MiB VRAM frame alignment, immediate free of `> 64 KiB` old GTT frames, existing-alias fast path preserving 2 MiB GPU PTEs, `VK_MEMORY_ALIAS_NOACCESS_BIT_RADV` (`PROT_NONE` whole-chunk `1w` CPU materialization satisfying `drm_gem_mmap` exact BO offset), atomic `moving_begin_chunk`, in-place 64 KiB `5w` demand pool reuse, `watch::retire_guarded` under block claims, plus `host_written_snapshot()` and single `texture_layout()` in `title_excess_plan`.
  - **Verification & run (`play-20261205-042502` vs. Stage 2B `-033325` & Baseline `-020125`):** 5/5 RX 7900 XT card tests passed (including `demand_2mib_pools_promote_and_preserve_bytes` and `VICTORY_DEMAND_VRAM=0`), `victory-gpu` **378 passed / exact 6 known**, `victory-hle` **170 passed / exact 5 known**, `victory-core` **35/35**, 0 warnings (`victory.source = b417d6cc73dbb7ba`). `demand VRAM pools` promoted **`690 / 2,909 MiB` (`2,218 MiB` saved vs. static**: `1w(2M)` `412/2199`, `5w(64K)` `278/710`) in `0.53 s` during loading (**0 chunks promoted during play**, `0` failed, `0` deferred hold, `12` deferred watch). Matched 2-min DXGI `vram` **`10,844` / `10,978 MiB` peak** (**`-2.27 GiB` vs. Stage 2B / `-4.51 GiB` vs. Baseline 2m / `-5.14 GiB` vs. Baseline peak**), free VRAM **`6,754 MiB`** (`+4.22 GiB` vs. Baseline), `vram - pool` **`4,700 MiB`** (`-2.33 GiB` vs. Stage 2B), `given back` **`53` blocks (`3,392 MiB`)**, `gpu_wait`/`prep`/`copy` flat within `0.07 ms`, Walk/Drive `norm@9500` `26.64 / 29.61 ms` (`-1.07 / -1.32 ms` vs. Baseline), `>= 60 ms` `0.23 % (10)`, `written_to_shown` `9.22 ms` (`0` `> 50 ms`), `victory-sweep` `36.82 → 31.75 ms`, `0` errors/refused/gaps `> 1.4 s`.
  - **Open follow-ups (in order):** (1) Bisect Stage B minor clothing glitch (`VICTORY_SSBO_VECTORIZE=0`); (2) `local/cache/pipelines/` holds three folders (`6cee4edfd12ca2c9`, `c8aafe266217eaf1`, `a6bf8df96525d886`) — ask before pruning.
  - **Gotchas:** Linux `drm_gem_mmap` enforces exact BO-start `vm_pgoff` (`within == 0`) and `VM_ALWAYS_VALID` rejects `PRIME_HANDLE_TO_FD`, so `1w` materializes whole 2 MiB chunks `PROT_NONE` (unlocking only the faulting 64 KiB page) while `5w` stays at 64 KiB grain; **NEVER push to `origin/main`** (push `origin main:rdna2-3` only, enforced by `.git/hooks/pre-push`).

- 2026-12-05 (`perf/reduce-vram`, `e4e4c97` Stage 1 + `e0cb7b9` Stage 2 + `ba58d18` Stage 2B, fast-forwarded onto `main`, pushed to `fork/main` and `origin/rdna2-3`; also `6a8696d` documenting `VICTORY_CROSS_QUEUE_JOIN=0` for 5800X3D/RDNA 4): shipped Phases 1–2 of deep VRAM reduction across three measured 2-min walk+drive runs (`play-20261205-025424`, `-031638`, `-033325`; zero pipeline rebuild on `6cee4edfd12ca2c9`, zero Mesa rebuild).
  - **Changes (`crates/victory-gpu/src/host.rs`, `host/place.rs`, `card_pool.rs`, `pool.rs`, `resource.rs`, `descriptor.rs`, `descriptor/host.rs`, `draw.rs`, `external.rs`, `texture.rs`, `README.md`, `run.conf.default`):** frame-paced `BURY_LAG` (`3` frames / `16` min / `128` cap); `card_pool` fullest-first + `trim(2)` + `<= 256 KiB` `HostList::between()` pooling + HVV `list scratch` `SPARE_KEPT 1 GiB → 128 MiB`; zero-copy `CreateCommittedResource3` `R32_UINT ↔ R9G9B9E5_SHAREDEXP` casting (`VICTORY_DIRECT_ALIAS=0` opt-out, RTV+UAV, on-demand source materialization); `pool.rs` `SPARE_WITH_ROOM 6 → 2` + fullest-first + small (`<= 256 KiB`) vs. large block segregation; proactive `Backing::Gone` reaping (`mapped_bytes == 0`, 15 s idle) below 84 %, `shrink_held(64 MiB/s)` for unmapped top mips, `VICTORY_POOL_MOVE=1` by default (`=0` off) with `leaving` tracking and sparse (`< 35 %`) block draining below 84 %; single-lock `first_viewed_positive()` snapshot and out-of-lock guest-mapping probes.
  - **Verification & results (`play-20261205-031638` & `-033325` vs. Baseline `-020125`):** `victory-gpu` **378 passed / exact 6 known**, `victory-core` **35/35**, 0 warnings (`victory.source = c6d6b5b3e6424910`). Matched 2-min DXGI `vram` **`15,461` (`16,108` peak) → `12,828–13,165 MiB`** (**`-2.24 to -2.57 GiB` at 2m / `-2.87 to -3.20 GiB` vs. peak**), free VRAM **`2,431` (`2,003` end) → `4,775–4,974 MiB`**, `pool` **`7,104 → 5,824–6,080 MiB`** (`20–40` whole 64 MiB blocks returned vs. `1–5`), `HostList`s alive `-70 %`, `card_pool` `-512+ MiB`, `list scratch` `-304 MiB`, `R9G9B9E5` aliases `59 → 0` copies (`524k+` zero-copy hits), Walk M1 `norm@9500` **`27.71 → 26.14–26.26 ms`**, Drive M2 **`30.93 → 29.27–29.41 ms` (best drive yet)**, `0` errors/refused/gaps `>1.4 s`. User confirmed visuals and feel clean.
  - **Open follow-ups (in order):** (1) **VRAM Phase 3 (`perf/vram-static-pools`)**: demand-backed 2 MiB chunks for static write-combined UM pools `1w` (`2,199 MiB`) + `5w` (`710 MiB`) where GPU only reads `~493 MiB`, plus single-`texture_layout` / lock-free `HOST_WRITTEN` cleanup for `victory-sweep` CPU time (`36.8 ms` background avg); (2) publish `main` to `origin/rdna2-3` on user approval; (3) bisect Stage B minor clothing glitch (`VICTORY_SSBO_VECTORIZE=0`); (4) `local/cache/pipelines/` holds three folders (`6cee4edfd12ca2c9`, `c8aafe266217eaf1`, `a6bf8df96525d886`) — ask before pruning.
  - **Gotchas:** `victory-gpu` now has **378** passing + exact 6 known (`victory-hle` 170 + known 5, `victory-loader` 87/87, `victory-core` 35/35, card tests 3/3); **NEVER push to `origin/main`** (push `origin main:rdna2-3` only, enforced by `.git/hooks/pre-push`).

- 2026-12-05 (`perf/streaming-visuals-stage2`, `6f22413` + `d850c55` + `ab4c773`, fast-forwarded onto `main`, pushed to `fork/main` and `origin/rdna2-3`): shipped Stage 2 texture-streaming, visual-stability, and RADV winsys fixes across three measured 4-minute high-speed drives (`play-20261205-011427`, `-014040`, `-020125`; zero pipeline rebuild on `6cee4edfd12ca2c9`, `RADV_BUILD_ID` unchanged).
  - **Changes (`crates/victory-gpu/src/resource.rs`, `draw.rs`, `texture.rs`, `descriptor/host.rs`, `watch.rs`, `lib.rs`, `um.rs`, `um/lazy.rs`, `crates/victory-hle/src/modules/xmem.rs`, `xmem/bind.rs`, `patches/mesa.patch` / `radv_amdgpu_bo.c`):** mapped-mip clamping (`mapped_base_level`/`sharpest_mapped_mip`) + `over_cap` alignment + keeping partial-same slots in `partly` mode; skipped `at == 0` in `HostHeap::note_buffer` (stopping `SPANNED[0]` poisoning and bogus `STALE` evictions); real-frame-interval `TextureQueue::later` backoff (`12..48` frames), tabled partial throttle `30 → 6` frames, `wake_texture_stream` room thaw `192 → 1024`, `xmem` `remapped` wakeups; stricter `Kin::Moved`/`Kin::Sized` format+swizzle check; bounded paged-pool `um_shown` chunks to `<= 2 MiB` in `radv_amdgpu_um_show` (fixing `um_shown_longest` full RB-tree walks under `um->lock` with zero extra `GEM_VA` calls); zero-overhead `lazy::span_added(at)` invalidation in `um::span`; kept `null_for` on `mirror(later=true)` / `unmake` and default `D3D12_DEFAULT_SHADER_4_COMPONENT_MAPPING` in `neutral_for` (reverted Stage 2B neutral-placeholder experiment that caused white tires/trunk, highway shadow flicker, and colored startup ground).
  - **Verification & final 4-min drive (`play-20261205-020125` vs Stage 1 `-001841` & Baseline `-234455`):** `victory-gpu` **372 passed / exact 6 known**, `victory-hle` **170 passed / exact 5 known**, RX 7900 XT card tests **3/3 passed**, 0 compiler warnings (`victory.source = 7a79574653926f5b`). `not-all-mapped` **`+43.7k → +5.7k (-87 %)`**, `uploaded` **`64.5 → 41.6 GB (-35 %)`**, `away_to_upload` **`325 → 252 ms (-22 %)`**, RADV `copies taken away` **`0.12 → 0.048 ms/call` (`med 34.7 ms / 10 s`, 2.5× faster than Stage 1)**, `1% low` **`16.6 fps`**, `p99.9` **`68.1 ms` (all-time best)**, `>=60 ms` **`0.40 %`**, `preparing_ms` **`4.99 ms`**, `card busy` **`99.0 %`**, `0` errors/refused/gaps >1.4 s. User confirmed visuals were much better (no green textures, reduced flicker, normal dark materials & shadows) and approved merge.
  - **Open follow-ups (in order):** (1) Bisect Stage B minor clothing glitch (`VICTORY_SSBO_VECTORIZE=0` reuses `c8aafe266217eaf1`; source audit found `nir_opt_load_store_vectorize.c:1423-1461` clears `robust_modes = 0`, disabling NIR's 32-bit wrap-around guard `[inference]`); (2) optional future streaming pass if user returns to area-load black road pops; (3) `ME_WAITING_ON_PARTIAL_FLUSH` (36.9 %) and `idle, no shading` (10.9 %) vs `SDMA_BUSY` (8.2 %); (4) `SPLIT` `steps` (3.68 ms) and `heaps` (1.27 ms); (5) `local/cache/pipelines/` holds three folders (`6cee4edfd12ca2c9`, `c8aafe266217eaf1`, `a6bf8df96525d886`) — ask before pruning; (6) defer `e5e1ba4`/`5b4bfc6` to next shader-translator round.
  - **Gotchas:** Do **NOT** put `neutral_for` (`0x80` grey) into `HostHeap::mirror(later=true)` or `HostHeap::unmake`, and do **NOT** channel-zero `neutral_for` swizzles; `victory-gpu` now has **372** passing + exact 6 known (`victory-hle` 170 + known 5, `victory-loader` 87/87, `victory-core` 35/35, card tests 3/3); **NEVER push to `origin/main`** (push `origin main:rdna2-3` only, enforced by `.git/hooks/pre-push`).

- 2026-12-05 (`perf/highspeed-streaming-audit`, `6b70334`, fast-forwarded onto `main`, pushed to `fork/main` and `origin/rdna2-3`): added `tools/drive-audit.py` (`8af59dd`), ran a 4-minute high-speed driving baseline (`play-20261204-234455`), and shipped Stage 1 streaming & pop-in fixes (`6b70334`, zero pipeline rebuild on `6cee4edfd12ca2c9`).
  - **Changes (`crates/victory-gpu/src/resource.rs`, `host.rs`, `descriptor/host.rs`, `texture/pass.rs`, `draw.rs`, `records.rs`, `README.md`, `docs/ARCHITECTURE-PERF.md`):** decoupled stand-in preservation from soft admission pauses (`stand_in_room_lately()` up to the hard cap, 2-bit cached per 100 ms); scaled default texture room/eviction lines from `86 % / 92 %` to `90 % / 94 %` on ≥ 16 GiB DXGI budgets (leaving `1.1–1.8 GiB` below DXGI budget on 20 GB cards; explicit `VICTORY_TEXTURE_ROOM_*` overrides always win; `< 16 GiB` unchanged); raised background texture-pass rider ring `LISTS` `4 → 12` (`AGAIN` `8 → 12`) with `OWN_PASS_BACKLOG_MS = 8` on the background thread when `on_time >= 256`; switched `Canon::free` from LIFO `Vec` to FIFO `VecDeque`.
  - **Verification & 4-min high-speed drive (`play-20261205-001841` vs baseline `-234455`):** `victory-gpu` **371 passed / 5 known** (all new room/stand-in/plan tests passed), 0 compiler warnings. `written_to_shown` **50.34 → 15.57 ms (-69 %; M4 82.0 → 15.2 ms; >50 ms windows 12 → 1)**, peak `due` queue **28,587 → 7,999 (-72 %)**, overwritten before upload **2,815 → 277 (-90 %)**, `"no room"` bursts **285 → 107 (-62 %, 0 for first 2m 28s, peak VRAM 88.5 % < 94 % cap)**, VRAM evicted **13,064 → 11,342 MB (-13.2 %)**, `norm@9500` **31.11 / 30.83 → 30.87 / 30.26 ms**, raw FPS **33.9 / 32.7 → 34.6 / 35.0**, `p99` **53.62 → 52.34 ms**, `>=60 ms` **0.54 → 0.43 % (-20 %)**, worst 2nd-half second **20.9 → 24.8 fps**, `1% low` **15.9 → 16.2 fps**, `0` errors/refused/gaps >1.4 s. User confirmed visuals were much improved.
  - **Open follow-ups (in order):** (1) **Stage 2 (`perf/streaming-visuals-stage2`)**: investigate remaining 3 visual symptoms observed in the 4-min drive — (a) medium-distance textures turning green for up to ~1 s before becoming proper upon approaching, (b) black/grey ground textures on new-area loads, (c) distant light flickers; (2) track/bisect minor clothing visual artifact from Stage B (`VICTORY_SSBO_VECTORIZE=0` reuses `c8aafe266217eaf1`); (3) `ME_WAITING_ON_PARTIAL_FLUSH` (36.9 %) and `idle, no shading` (10.9 %) vs `SDMA_BUSY` (8.2 %); (4) `SPLIT` `steps` (3.68 ms) and `heaps` (1.27 ms); (5) `local/cache/pipelines/` holds three folders (`6cee4edfd12ca2c9`, `c8aafe266217eaf1`, `a6bf8df96525d886`) — ask before pruning; (6) defer `e5e1ba4`/`5b4bfc6` to next shader-translator round.
  - **Gotchas:** `victory-gpu` now has **371** passing + known subset of 6 (`victory-hle` 170 + known 5, `victory-loader` 87/87, `victory-core` 35/35, card tests 3/3); **NEVER push to `origin/main`** (push `origin main:rdna2-3` only, enforced by `.git/hooks/pre-push`).

- 2026-12-04 (`fix/staging-linger-low-ram`, `ae9cce2`, fast-forwarded onto `main`, pushed to `fork/main` and `origin/rdna2-3`): diagnosed two 16 GB RAM / 16 GB VRAM user OOM logs (`CRASH_OUT_OF_RAM/play-20261204-215449.log` and `-223945.log`, both killed by `SIGTERM` once `shared` + RSS exceeded `MemoryMax` + 2 GiB swap while `6.2 GB` VRAM remained free; `1,140–1,600 MiB` of empty lingering staging blocks from `84c27eb`/`0b3ecee` tipped the borderline `9.7–10.7 GiB` caps).
  - **Changes (`crates/victory-gpu/src/host.rs`, `pool.rs`, `README.md`, `run.conf.default`):** added `total_physical_ram()` via `GlobalMemoryStatusEx`, switched `STAGING` to lazy init disabling the 2-minute staging linger automatically on ≤18 GiB RAM hosts (reclaiming emptied blocks past `STAGING_KEPT=2` / 32 MiB after the 5 s rest) while leaving >18 GiB hosts untouched (`120 s`, `2,560 MiB`), and exposed `VICTORY_STAGING_LINGER_MB` (`0..=2560`, also in the `F1` menu).
  - **Verification & regression run (`play-20261204-231736`, go `22:19:57` UTC):** `victory-core` **35/35**, `victory-gpu` **368 passed / exact 6 known** (2 new `pool::tests`), clean release build (`6cee4edfd12ca2c9`, `0` to make). Startup logged `linger_mb=2560 blocks=160 linger_ms=120000 total_ram_mb=31169 source="default"`. Run: **34.3 fps mean / 34.2 median**, walk `27.70 ms` @ 9,500 draws, drive `31.96 ms`, `[10–12k]` `34.0 fps`, `2,686 MB` free VRAM, `written_to_shown` `37.80 ms`, `2,528 MB` staging held, `0` errors/refused/gaps > 1.4 s.
  - **Open follow-ups (in order):** (1) Track/bisect minor clothing visual artifact from Stage B (`VICTORY_SSBO_VECTORIZE=0` reuses `c8aafe266217eaf1` immediately); (2) investigate `ME_WAITING_ON_PARTIAL_FLUSH` (36.9 %) and `idle, no shading` (10.9 %) vs `SDMA_BUSY` (8.2 %, pool 15 `AMDGPU_VA_OP_REPLACE` `vm->last_update` waits `[inference]`); (3) `SPLIT` shows `steps` (3.68 ms) and `heaps` (1.27 ms) dominate `preparing_ms`; (4) `local/cache/pipelines/` holds three folders (`6cee4edfd12ca2c9` active 7.8 G, `c8aafe266217eaf1` 7.9 G, `a6bf8df96525d886` 8.4 G) — ask user before pruning; (5) defer `e5e1ba4`/`5b4bfc6` to the next shader-translator round.
  - **Gotchas:** `victory-gpu` now has **368** passing + known 6 (`victory-hle` 170 + known 5, `victory-loader` 87/87, `victory-core` 35/35, card tests 3/3); **NEVER push to `origin/main`** (push `origin main:rdna2-3` only, enforced by `.git/hooks/pre-push`).

- 2026-12-04 (`perf/audio-dsp-fastpath`, `11575d5`, fast-forwarded onto `main`, pushed to `fork/main`): diagnosed a user audio-stuttering report (`AUDIO_STUTTERING.log`, Stage B `6cee4edfd12ca2c9` on RX 7900 XTX + `deps/wine-11.22` + `lsfg-vk 2x` + `VICTORY_FRAME_INTERVAL_MS=10` + FSR performance / 0.35 LOD, 100 % CPU-bound with `gpu_wait_ms` 1.94 ms and `list::thin` 77.8 ms avg / 143.4 ms max) and fixed the audio-side hotspots introduced in PR #19 (`e942fb1`).
  - **Changes (`crates/victory-hle/src/modules/dsp.rs`, `dsp/convolve.rs`, `audio.rs`, `README.md`):** share one FFT table per title block size (`1024`/`2048`), cache precomputed IR frequency-domain partitions (`Arc<[(Vec<f32>, Vec<f32>)]>`, 128-bit content key, cap 256) outside the lock so reactivated room/car/radio IRs skip the 206-FFT synchronous `XDspActivate` rebuild (`4.53 ms` native on 7800X3D for 103 partitions), stage `XDspSubmitCommand` inputs in a reusable per-convolver buffer (zero per-block heap allocs, aliasing-safe), add `VICTORY_DSP_CONVOLVE=0` A/B toggle, and raise `victory XMA decoder` thread priority to `THREAD_PRIORITY_ABOVE_NORMAL`.
  - **Verification:** `victory-hle` **170 passed / exact 5 known** under Wine (4 new tests), clippy 0 new warnings, `a_block_of_a_long_reverb_costs` `0.061 ms` / `21.3 ms` block under Wine, release `victory.exe` built and user boot-tested with no regression.
  - **Open follow-ups (in order):** (1) Track/bisect minor clothing visual artifact from Stage B (`VICTORY_SSBO_VECTORIZE=0` reuses `c8aafe266217eaf1` immediately); (2) investigate `ME_WAITING_ON_PARTIAL_FLUSH` (36.9 %) and `idle, no shading` (10.9 %) vs `SDMA_BUSY` (8.2 %, pool 15 `AMDGPU_VA_OP_REPLACE` `vm->last_update` waits `[inference]`); (3) `SPLIT` shows `steps` (3.68 ms) and `heaps` (1.27 ms) dominate `preparing_ms`; (4) `local/cache/pipelines/` holds three folders (`6cee4edfd12ca2c9` active 7.8 G, `c8aafe266217eaf1` 7.9 G, `a6bf8df96525d886` 8.4 G) — ask user before pruning; (5) defer `e5e1ba4`/`5b4bfc6` to the next shader-translator round.
  - **Gotchas:** `victory-hle` now has **170** passing + known 5 (`victory-loader` 87/87, `victory-gpu` 366 + known 6, card tests 3/3); **NEVER push to `origin/main`** (push `origin main:rdna2-3` only, enforced by `.git/hooks/pre-push`).

- 2026-12-04 (`fix/unwind-safety`, `99bce44`, fast-forwarded onto `main`, pushed to `fork/main` and `origin/rdna2-3`): diagnosed three user crash logs (`CRASH_RDNA4_9070XT.log`, `CRASH_MISSION.log`, `CRASH_MISSION_2.log`): the hang (`+0x2215c35`) and `-1` link fault (`+0xad533c`, `rsi=0xb13ffff`) were pre-`ddf57e7` range-allocator bugs already fixed on `origin/rdna2-3`, while Crash #1 of `CRASH_MISSION_2.log` (`ntdll.dll+0x46b37`, `read 0x8`) was an unhandled AV inside `ntdll!RtlVirtualUnwind2` triggered by `victory-hang-watch` → `victory_loader::dump_stacks()` → `unwind_into()`.
  - **Fix (`crates/victory-loader/src/crash.rs`, `stacks.rs`):** pre-validate `UNWIND_INFO` chains, `FrameRegister`/`FrameOffset`, allocations, save offsets, machframes, and stack bounds before `RtlVirtualUnwind` (preserving `pop*; ret` epilog tails), plus a first-chance VEH fault guard (`victory_try_call_guarded` Win64-ABI trampoline saving/restoring callee-saved GPRs and `xmm6..xmm15`) installed before `SuspendThread` and an RAII `ResumeOnDrop` guard in `frames_of`.
  - **Verification & regression run (`play-20261204-220341`, go `21:06:22` UTC):** `victory-loader` **87/87** passed (including live `RtlVirtualUnwind2` `read 0x8` recovery and null `FrameRegister` tests), `victory-hle` 166 / exact 5 known, clippy clean, cache `6cee4edfd12ca2c9` reused (`0 to make`). Run: **33.7 fps mean / 33.6 median**, walk `27.77 ms` @ 9,500 draws (`0` walk ≥ 60 ms), `[10–12k]` `33.8 fps` (identical to `-202938`), drive `32.65 ms` (`0` ≥ 100 ms, max `82.1 ms`), `written_to_shown` `35.01 ms`, `2,651 MB` free VRAM, `0` errors/exceptions/refused/gaps > 1.4 s.
  - **Open follow-ups (in order):** (1) Track/bisect minor clothing visual artifact from Stage B (`VICTORY_SSBO_VECTORIZE=0` reuses `c8aafe266217eaf1` immediately; brief startup audio cutouts also noted); (2) investigate `ME_WAITING_ON_PARTIAL_FLUSH` (36.9 %) and `idle, no shading` (10.9 %) vs `SDMA_BUSY` (8.2 %, pool 15 `AMDGPU_VA_OP_REPLACE` `vm->last_update` waits `[inference]`); (3) `SPLIT` shows `steps` (3.68 ms) and `heaps` (1.27 ms) dominate `preparing_ms`; (4) `local/cache/pipelines/` holds three folders (`6cee4edfd12ca2c9` active 7.8 G, `c8aafe266217eaf1` 7.9 G, `a6bf8df96525d886` 8.4 G) — ask user before pruning; (5) defer `e5e1ba4`/`5b4bfc6` to the next shader-translator round.
  - **Gotchas:** `victory-loader` now has **87/87** passing tests (`victory-gpu` 366 + known 6, `victory-hle` 166 + known 5, card tests 3/3); **NEVER push to `origin/main`** (push `origin main:rdna2-3` only, enforced by `.git/hooks/pre-push`).

- 2026-12-04 (`upstream-1204-r2`, fast-forwarded onto `main`, pushed to `fork/main` and `origin/rdna2-3`): upstream fifth round (`origin/main` `1152b9c..b2449c4`, 33 commits tested via `git merge-tree`; 23 clean commits cherry-picked with `-x`, zero pipeline rebuild on `6cee4edfd12ca2c9`, recorded in `docs/ARCHITECTURE-PERF.md`).
  - **Key picks:** tight texture alignment (`51704b2` + `12b71f7`, `D3D12_RESOURCE_FLAG_USE_TIGHT_ALIGNMENT`, RX 7900 XT `tier=1`), submission send-buffer reuse & 10 s / 768 MB idle trim (`d7ee411`), 16-bit range allocator TOCTOU lock wrap & `0xffff` sentinel fix (`a8df01c`), plus 19 clean bug/HDR/loader/tool/test fixes (`500e68d`, `8f96ba9`, `68aed68`, `62bb91e`, `8b9df40`, `f374dbf`, etc.). Skipped 10 commits (two `victory-shader/src` chores that would invalidate all 99,326 pipelines, conflicting residency-census logging, optional `VICTORY_GAMERTAG`, revert pair, absent `gttsize` block, trivial `indirect.rs` chore).
  - **Verification & run (`play-20261204-202938`, visually clean):** `victory-gpu` 366 passed / exact 6 known (all 6 `host::send` + 500-read tight-texture GPU test passed), `victory-hle` 166 / exact 5 known, `victory-loader` 85/85, card tests 3/3. Measured run (+803 more draws/frame than Stage B, 10,134 avg): live texture blocks `117 → 102`, host texture evictions **-68.4 % (`16,422 → 5,187 MB`)**, free VRAM at end **+836 MB (`2,000 → 2,836 MB`; `4,340 MB` at go)**, submission send memory **1 buffer alive (16.0 MB, 1 made)**, drive @ 9,500 draws **31.52 ms** (`-0.79 ms` vs Stage B), walk `gwait` **11.87 ms** (flat), `0` walk ≥ 60 ms, `0` drive ≥ 100 ms, `0` errors/refused.
  - **Branch & publishing flow (now in `AGENTS.md`):** `feature branch on fork` → fast-forward `main` (`fork/main`) → `git push origin main:rdna2-3` (after approval). **NEVER push to `origin/main`** (blocked by `.git/hooks/pre-push`).
  - **Open follow-ups (in order):** (1) Track/bisect minor clothing visual artifact from Stage B (`VICTORY_SSBO_VECTORIZE=0` reuses `c8aafe266217eaf1` immediately; brief startup audio cutouts also noted); (2) investigate `ME_WAITING_ON_PARTIAL_FLUSH` (36.9 %) and `idle, no shading` (10.9 %) vs `SDMA_BUSY` (8.2 %, pool 15 `AMDGPU_VA_OP_REPLACE` `vm->last_update` waits `[inference]`); (3) `SPLIT` shows `steps` (3.68 ms) and `heaps` (1.27 ms) dominate `preparing_ms`; (4) `local/cache/pipelines/` holds three folders (`6cee4edfd12ca2c9` active 7.8 G, `c8aafe266217eaf1` 7.9 G, `a6bf8df96525d886` 8.4 G) — ask user before pruning; (5) defer `e5e1ba4`/`5b4bfc6` to the next shader-translator round.
  - **Gotchas:** `victory-gpu` now has 366 passing + exact 6 known failures (`victory-hle` 166 + known 5, `victory-loader` 85/85, card tests 3/3); `tools/patch.sh vkd3d` may touch git index hash lengths in `patches/vkd3d.dxil-spirv.patch`; `local/perf/gpu-status.py 100` auto-saves to `local/perf/gpu-status-<ts>.txt`.

- 2026-12-04 (`perf-v3`, fast-forwarded onto `main`): two-stage perf pass targeting TLB/submission/barrier overhead (Stage A) and SSBO/UBO scalarization (Stage B), recorded at the end of `docs/ARCHITECTURE-PERF.md`.
  - **Upstream `origin/rdna2-3` workflow:** We now have push access to `origin` (`lobomfz/VIctory-xmem`) for our RDNA 2/3 branch `origin/rdna2-3`. Push **ONLY** to `origin/rdna2-3` (`git push origin main:rdna2-3`, after user approval) and `fork/main`; **NEVER push to `origin/main`** (also blocked mechanically by `.git/hooks/pre-push`). Upstream merge-conflict resolution will happen on a separate branch later.
  - **Stage A (`5b2585a`, runs `play-20261204-183440` & `play-20261204-184351` + `gpu-status-20261204-184756.txt`):** 2 MiB contiguous static VRAM for write-combined pools `1w` (2,199 MiB) & `5w` (710 MiB) via `phys_alignment` in `patches/mesa.patch` (`radv_amdgpu_bo.c`, winsys-only, `RADV_BUILD_ID` unchanged) and `VICTORY_STATIC_VRAM`; cross-queue submission joining (`VICTORY_CROSS_QUEUE_JOIN`, `JOINS=(24,128)`); narrow buffer-only copy barriers (dropping `COPY_DEST`/`TRANSFER_WRITE_BIT` CB/DB flushes when `dirty & COPIES == 0`); chunked `let_go_idle` sweep lock; always-on `SPLIT` preparing breakdown and `dstorage` 5 s stats. Cut `ExecuteCommandLists` 21.4 → 6.53/frame (-70 %), `full waits` 98–132 → 29.2/frame (-75 %), driver collapse max hold 142.5 → 15.5 ms (-89 %), `UTCL2_BUSY` 16.0 → 11.6 % (varying 11.6–15.2 % across routes), `ME_WAITING_ON_PARTIAL_FLUSH` 38.9 → 36.5 %, and walk/drive frame time @ 9,500 draws by **-3.16 / -3.31 ms** (30.96 → 27.80 ms walk, 34.54 → 31.23 ms drive; 0 walk frames ≥ 60 ms, 0 drive frames ≥ 100 ms).
  - **Stage B (`084ba17`, run `play-20261204-192136` + `gpu-status-20261204-192623.txt`):** `VK_EXT_pipeline_robustness` in `patches/vkd3d.patch` setting `storageBuffers` and `uniformBuffers` to `ROBUST_BUFFER_ACCESS_EXT` (`VICTORY_SSBO_VECTORIZE=0` to disable; mixes into `shader_interface_key`, new pipeline cache key `6cee4edfd12ca2c9`, 99,326/99,326 warmed in 468 s). Offline `isa_probe`: VMEM -30.75 % (`buffer_load_dword*` -43.78 %), SMEM -15.20 %, Code size -4.28 %, +0 VGPRs. Measured run: walk @ 9,500 draws **27.42 ms** (-0.38 to -0.47 ms vs Stage A; walk `gpu_wait_ms` 12.27 → 11.88 ms, worst-10 % **30.3 fps**, peak **42.0 fps**, 0 ≥ 60 ms & only 4 ≥ 45 ms), drive flat in streaming noise (32.31 ms, `gpu_wait_ms` 12.39 ms), `TA_BUSY`/`TCP_BUSY` 61.4 % / 62.2 % (-0.6 / -0.5 %).
  - **Open follow-ups (in order):** (1) Track/bisect minor clothing visual artifact seen in Stage B (test `VICTORY_SSBO_VECTORIZE=0` to confirm whether an SSBO vector boundary read is responsible, plus note brief startup audio cutouts that cleared before gameplay); (2) investigate `ME_WAITING_ON_PARTIAL_FLUSH` (36.9 %) and `idle, no shading` (10.9 %) vs `SDMA_BUSY` (8.2 %, pool 15 `AMDGPU_VA_OP_REPLACE` `vm->last_update` waits `[inference]`); (3) `SPLIT` shows `steps` (3.68 ms, `refreshes` 1.8 ms) and `heaps` (1.27 ms) dominate `preparing_ms`; (4) `local/cache/pipelines/` holds three key folders (`6cee4edfd12ca2c9` active 7.8 G, `c8aafe266217eaf1` 7.9 G, `a6bf8df96525d886` 8.4 G) — ask user before pruning.
  - **Gotchas:** `victory-gpu` now has 359–360 passing + known subset of 6 failures, `victory-hle` 166 + known 5, card tests 3/3 passing (`static_write_combined_pools_use_contiguous_vram` added); `tools/patch.sh vkd3d` may touch git index hash lengths in `patches/vkd3d.dxil-spirv.patch` (check `git diff` and restore if unchanged); `local/perf/gpu-status.py 100` auto-saves to `local/perf/gpu-status-<ts>.txt` (redirect stdout to `/dev/null` to avoid duplicates).

- 2026-12-04 (earlier): investigated why `gpu-fill` (`9cfc1c1`) regressed, and built & measured `gpu-fill-v2` (branched off `main` `ac988f8`, two stages, section 19 of `docs/ARCHITECTURE-PERF.md`).
  - **Autopsy of `gpu-fill`:** `VICTORY_SLOT_HINT=1` split `BB0` with a branch per texture (+115–123 % ACO latency, +64–80 % SGPR spills, and uncoalesced WC BAR stores raising `port_journal` 1.2 → 6.1–7.2 ms); `COPY_DEST`/`RESOLVE_DEST` on global barriers lowered via vkd3d+RADV to full EOP CB/DB flushes (0.675 µs == `wait_for_all`); `VICTORY_COMPUTE_QUEUE=1` had zero HW overlap (`CPG + CPC ≈ GUI_ACTIVE`) and +3.6 % idle.
  - **Offline sizing on RX 7900 XT:** WAR exec-only barriers (`NO_ACCESS -> NO_ACCESS`) measured 0.173 µs compute / 0.387 µs shading vs 0.439–1.024 µs RAW; mesh 128-prim culling `(0,0,0)` vs `SV_CullPrimitive` / dynamic counts differed by only 0.003 ms across 9,420 groups (dropped); `VICTORY_UNIFORM_GUEST_LOADS` + `VICTORY_CLUSTER_GUEST_LOADS` produced byte-identical DXIL across 19 non-RT shaders (kept off).
  - **Stage 1 (`f743f2b`, run `play-20261204-160342`):** background `victory-sweep` thread without 1.5 s `WHY_SYNC` settles, two-mask `(ran, dirty)` WAR-only & narrowed title barriers + compute-only joints, `VICTORY_BATCH_FINAL` on by default, `VICTORY_RENEW_IN_PASS`, 256-thread `ambient::mean()`, and 6 non-shader picks from `perf-processing`. Cut `idle_behind_us_ms` -73 % walk / -56 % drive, walk frames ≥ 60 ms to 1/1,769 (0.06 %), `active, shading` 87.6 %, visually clean; steady-state frame time flat (pre-crash drive 35.30 ms; last 30 s had an unplanned car crash animation) and `ME_WAITING_ON_PARTIAL_FLUSH` stayed 38.6 %.
  - **Stage 2 (`5d9cdfa`, `FORK_TRANSLATOR_REVISION = 2`, run `play-20261204-164928`):** remaining 30 `perf-processing` picks (`VICTORY_EARLY_DEPTH=1`, wave32 pixel lane fix, pure CSE, whole 32-byte record copy, FMA fix, cache pruning) + `VICTORY_RECORD_PLACES=1` & `VICTORY_RECORD_RANGES=1` on by default + 16-byte/8-byte SMEM alignment (`& !31` preserved across `records_copied`) + dominator-LCA (outside natural loops) fixed-descriptor placement. Offline `isa_probe` improved 19/19 shaders (-37.6 % ACO latency, -37.5 % SGPR spills); all 25,694 shaders translated and 99,326/99,326 pipelines warmed (0 errors/refused). Run: **31.8 fps** raw, **30.61–30.96 ms walk / 34.54 ms drive @ 9,500 draws** (-0.6 to -0.83 ms vs `main` `31.23 / 35.37 ms`), worst window **27.9 fps** (all-time best), walk frames ≥ 60 ms **1/1,890 (0.05 %)**, `written_to_shown` **16.14 ms** (-68 %), `longest_touch_wait_ms` **3.56 ms** (-73 %), `heaps' records` **1.39 ms** (flat), `UTCL2_BUSY` 12.2 → 16.0 %, `ME_WAITING_ON_PARTIAL_FLUSH` 38.9 %.
  - **Outcome & open next:** user confirmed Stage 2 looked stunning; `main` fast-forwarded onto `gpu-fill-v2` and pushed to `fork`, and the 5 older pipeline-cache folders in `local/cache/pipelines/` were pruned (`VICTORY_CACHE_PRUNE=1`). Next perf frontier is VMEM/texture-cache/UTCL2 latency and geometry/rasterization (`TA` 62 %, `TCP` 62 %, `UTCL2` 16 %, `GE` 38 %, `DB` 35 %) plus watching `preparing_ms` creep (4.86 → 5.90 ms walk).
  - **Gotchas:** `victory-gpu` now has 358 passing + exact 6 known failures (`victory-hle` 166 + known 5, `victory-shader` 291/291, `victory-core` 35/35); `isa_probe` needs `--features=host` and `RADV_DEBUG=shaderstats`; `a_typed_buffer_carries_its_places_only_when_asked` must explicitly set `CARRY_RANGES_HERE=Some(false)` when `VICTORY_RECORD_RANGES` defaults on.

- 2026-12-04: upstream's fourth round is on `main` and pushed (the branch `upstream-1204` is gone), section
  18 of the record. `origin/main` went 842767a to 1152b9c, 73 commits; 26 are picked with `-x`: input, the
  DualSense additions, the menu in sections with `F10`, HDR (`VICTORY_HDR=1`), the first-run flow, the warm
  fixes (8 workers where 10), Series S, `tools/backup-saves.sh`, and for the frame ba02ef7 (the guards'
  lock taken 256 blocks at a time in a remap), 0e8e798 (`VICTORY_KEEP_HOST_BUFFERS=1`, off) and cd62376.
  Builds; the suites fail their known sets only; the card test passed. Its run (`play-20261204-002052`):
  31.2 / 35.2 ms at 9,500 draws where 31.7 / 34.9 were, nothing of the frame moved; one flush held the
  driver's lock 153 ms (not from a pick [inference]); allocators are made again for age 42 times a second
  with the switch off. The run with `VICTORY_KEEP_HOST_BUFFERS=1` (`play-20261204-002810`): no allocator
  made again, the frame and a flush's usual holds unchanged (29 to 56 ms), the 153 ms did not come again
  (nor in 12 of 13 runs before); the switch stays off. What was left out and could still be taken is
  issue 21 of the fork, in order: a translator round for e5243e4 (the blinking bands on glass at their
  cause; a new key for every shader, `shaders` and `warm`); the port of 34b9685 and e09d42e to the
  records' copy; the rest. Nothing of it is in progress. Not reported by the user: how the menu in
  sections looked in play. Gotchas: `run.conf.default` is ported
  by hand (rows only for switches in this tree; a test of `victory-core` wants a label on every row);
  `docs/CHANGES-FROM-UPSTREAM.md` is of 2026-12-02 and says the menu is not here.
- 2026-12-03, end: `setup.sh` stopped a user at the Mesa step with a hash that was this patch's own: a plain
  `git diff` shortens object names by the checkout's size (7 digits here, 8 there). `radv_compiler` now
  writes the diff with full names and fixed options; the check hash is b9ff86045cb41bb1, the id RADV keys
  on is unchanged (0e9a395, on `main`, pushed). Gotcha: never hash a plain `git diff`.
- A user's logs of an RX 9060 XT 16 GB were read (`~/Downloads/play-20261203-185231.log` holds all three
  sessions; medium preset, 1440p, FSR balanced, 33 ms): at the cap in 60 % of the windows; in heavy scenes
  25.9 fps, 39.5 ms at 8,250 draws with the card 98 % busy; the card's memory down to 0.8 GB free and
  textures late by seconds. Their driver printed no lock line and the stretch was 1 GiB: a build older than
  `main`, the Mesa step having stopped. Nothing of it is in the record: no run of ours.
- 2026-12-03, issue 20 (open; its record is on `main`, the branch is gone), section 17 of the record.
  Read: every root view's address goes to its program as host words and is read with no end emitted; the
  translator knows no size; the stretches come from `draw.rs` `root_word` alone. Built and run
  (`play-20261203-231102`): a root view wanted 64 KiB as a constant buffer, to its title buffer's end as
  another view, the stretch where no buffer holds it or the stage follows addresses. Nothing got better: as
  many pages shown at once, the stretch onward came first as before (the run did not split root views by
  kind: who wanted first hides the bounded ones; only calls counted by kind would), the memo was
  emptied 1,400 to 3,900 times a second (5,400 lookups a frame) and the drive's frame was about 1 ms
  slower; the user saw more stutter. It is out (`docs/tried/root-view-extent.patch`); `crates` is as it
  was. Open, in order: how root views split by kind and buffer (a frame listing of the diagnostics build,
  or one session with calls counted by kind and pool); how far another reader names pages past them; the
  view records' once-only wants; the kernel's pool.
- 2026-12-03, last: two changes of others are on `main` and pushed (5cd4c31), section 16 of the record. Pull
  request 19 of the fork merged and closed (the audio DSP's mono convolutions are computed: radio, phone,
  reverbs; `VICTORY_DSP_DUMP=1`), and kroeeee-eeee's 560437d picked with `-x`
  (`VICTORY_DSTORAGE_LIBDEFLATE=1`, off by default, new C dependency libdeflate 1.26.1). Both build;
  `victory-hle` fails its 5 known only. No measured run: the user verified in play and said to merge.
  Not measured here: frame time with the convolutions on the audio thread; libdeflate's gain on this machine.
  A run at 1080p without upscaling: `./run.sh play VICTORY_OUTPUT=1920x1080 VICTORY_FSR=0
  VICTORY_RENDER_SCALE=1.0` (an empty `VICTORY_FSR=` is refused).
- 2026-12-03, night: issue 18 is closed and merged; its follow-up is issue 20 of the fork. Section 15 of the
  record has every step. What a first touch (and everything else that touches GPU memory) waits for: a
  `GEM_VA` call asleep in the kernel's pool of command memory for page table updates (`amdgpu_sa_bo_new`,
  1 MB [from memory of the kernel's source]) with the reservation of the title's address space held; it
  happens when a flush makes 300 calls and more, 45 times on a drive. Three traced runs; the trace script
  (`local/perf/wine-trace.bt`, not in git) now times waits for a reservation and for that pool by entry and
  return. The second trace's sleep times were wrong and are withdrawn in the record.
- On `main` from it: the driver's lock line by who takes it; staging blocks that stay 120 s and are 16 MB
  (stalls by their making 13 to 3 on a drive; about 1.5 GB more RAM held, noted on issue 9); the driver's
  per-buffer index of shown ranges; counts on the `lazy pages:` line (shown at once by who first wanted the
  address; shown pages at their unmap asked for, only touched, neither); a root view's stretch onward at 64 MB
  where 1 GiB was (`VICTORY_ONWARD_MB`): a copy taken away holds the driver's lock 0.05 ms where 1, maps wait
  half as long, and the user saw barely any flicker.
- Tried and out, under `docs/tried/`: the residency's thread at normal priority; a driver thread that wrote
  ranges ahead (a burst larger than the pool cannot be spread); the stretch at 16 MB (more flicker, wrong
  textures, sound cut; no figure better); pages shown only when asked for lately (`show-when-asked.patch`:
  a third fewer ranges on the walk, a tenth on the drive, more flicker).
- Open, in order: issue 20 (how far a translated shader reads past a root view's address; half of the pages
  shown to the card are covered by that stretch alone); the kernel's pool (`AMDGPU_IB_POOL_SIZE`, for whoever
  builds the kernel); the text missing on some signs (seen with 64 MB, may be older, not looked into); where
  the flicker of earlier runs came from (it was there without that day's changes; not looked into).
- Gotchas of this session: `commit.draft()` does not see files written by a script (`take` them); a `kprobe`
  in the trace script recorded nothing where `fentry` does; a trace started on a running game hung, start it
  before the game; durations from scheduler probes must be checked against entry and return times.
- 2026-12-03, late: issue 6 is closed and merged (`main` at 955b1a8). Issue 18 of the fork (a first touch of
  title memory takes up to a frame) is on the branch `first-touch-mapping`, section 15 of the record. Read: a
  wait for `Um::state` is a wait behind someone else's call of the driver, so the driver's mapping call is the
  one suspect; in the trace of 2026-12-02, 126 of 128 slow mapping calls made no slow system call of their own:
  they wait for the driver's lock (`um->lock`), which is held across `GEM_VA` calls by unmaps, flushes, a
  move's swap [inference for who]. Built: the driver's lock by who takes it, a line every 10 s
  (`patches/mesa.patch`, winsys only, pipeline key unchanged, Mesa rebuilt). Its run (`play-20261203-175403`):
  a map's own work is under 3 ms and it waits 19 to 41 ms for the lock on the drive; the longest holder is the
  flush at a submit (36 to 54 ms, also 31 to 42 on the walk), the largest in sum the taking away of copies
  (1.5 ms a call for a walk over every shown range, 1.4 s of every 10 s); the lock is held 23 % of the drive.
  Open, the user's to choose: (1) a copy taken away without the walk (a per-pool index in the driver, and the
  pages of one write in one call); (2) what makes a flush take a frame: a traced run with sudo
  (`local/perf/wine-trace.sh`; its RADV probes name functions that were renamed since) [inference from the old
  trace: `GEM_VA` waiting for the shared reservation while a recording thread creates a buffer].
- 2026-12-03, evening: issues 14 and 3 are closed, their branches merged into `main` (8af3ff0) and deleted.
  Issue 6 of the fork (the guards' lock on the drive) is on the branch `guards-lock` (not pushed, not on
  `main`), section 14 of the record. The issue's suspect is out (the kernel's read and write take the lock 0.2
  times a frame). Built: a line of the frame lines with every taker of the lock and the parts of a page's
  making. Its run (`play-20261203-172854`): a fault on lazy memory held the lock shared up to 39 ms while the
  driver mapped its page, and all others waited 3.3 ms a frame. Built: the page is made before the lock is
  taken (`watch::open_touched`). Its run (`play-20261203-173829`): waits 0.21 ms a frame, none over 6 ms; the
  frame and the dips unchanged (the slowest windows 21.7 to 22.9 fps, preparing up 0.5 to 1 ms, not explained).
  The dips go with the making of pages, not with this lock: the driver's mapping call (27 to 35 ms) and waits
  for `Um::state` (12 to 46 ms). Kept by the user (nothing wrong seen; the frame's figures inside the spread of
  the day's runs, the slowest window the lowest of five by 1.1 fps; a control is the revert of 70575d5) and
  merged into `main`. Issue 6 has no comment and is open. Next: who waits for `Um::state` and why the driver's
  mapping call takes a frame (the residency holds that lock across its calls of the driver).
- 2026-12-03, later still: issue 3 of the fork, on the branch `ram-pools-card-reads` (off `floor-l2-mode2`, not
  pushed, not on `main`), section 13 of the record. Built: the `page reads:` line (`VICTORY_PAGE_READS=1`). Its
  run (`play-20261203-164235`): pool 15 is one buffer use in 9,000, so the two unbuilt changes of
  `docs/DESIGN-UM-COPIES.md` are not worth building for frame time; pool 7 holds 44 % of the uses a frame of
  title buffers in place, in RAM, written by the CPU each frame. Sized on the floor (`floor_buffer_reads`, the
  `L` rows of `floor_mesh`): a read from shared memory costs nothing back to back and 0.5 to 3.7 microseconds
  more behind a barrier, 0.3 to 1.4 ms a frame for pool 7 [inference]; nothing proposed. The tables' marks of
  pages the card reads in its copy of the view heap are out (`records::in_copy`); run `play-20261203-170336`:
  marks 42,296 to 0 a frame, a fifth fewer pages watched, pool 7 and the frame unchanged. Kept for now by the
  user, who saw nothing new. Not settled: whether it has any bad effect (one run, the log's few more warnings
  not looked into); a control is the revert of 9561dae. Issue 3 is not closed or commented on yet.
- 2026-12-03, later: issue 14 of the fork, on the branch `floor-l2-mode2` (not on `main` until the user says). The
  floor ran four times, `RADV_LAZY_L2_WRITEBACK` unset and 2, without and with `nosam` (section 6 of the record,
  "The floor with `RADV_LAZY_L2_WRITEBACK=2`"; `local/perf/floor-l2-20261203-151718/`). Lines read again from
  system memory behind a barrier are refills (0.60 to 0.01 microseconds); first reads and constants set every
  dispatch under `nosam` hold; a record chain falls by 0.18 of 0.49. Step 14 is closed: at most about 0.75 ms a
  frame [inference], the mode stays off. No game run, no change of default. The floor's header prints the mode.
  Not looked into: why `after(DRAWS)` and `after(SHADERS)` did not move, and why a first read from the card costs
  0.27 when a refill costs 0.01.
- 2026-12-03: upstream's features for the player are on `main` and pushed (65 picks and one port; section 12 of
  the record): frame generation, keyboard and mouse, DualSense and DualShock, the `F1` menu with presets, the
  interface plane, black bars, LOD and glass switches. FSR stays `VICTORY_FSR`; `run.conf.default` is new (the
  menu's rows). `victory-gpu` fails 6 now, not 11 (`AGENTS.md`). With `run.conf` as it is no figure moved
  (`play-20261203-154135`: 31.3 / 35.1 ms at 9,000 draws where 31.6 / 34.7 were).
- Frame generation: with AMD's proxy the game rendered 22 fps where 29 were; direct
  (`VICTORY_FIDELITYFX_FRAMEGEN_DIRECT=1`) rendered 28.6 and showed 58 a second, but without
  `VICTORY_UI_PLANE=3840x2160` the interface glitches. The user tried the three together: the interface is whole,
  fast moving objects still ghost. The README warns to set the three together.
- `run.sh` stops on a binary older than the checkout (`victory.source`, written by `build.sh`; `RUN_STALE=1`) and
  on frame generation without its DLL, with a desktop notification (tried on GNOME only). After a commit that
  touches source, build before a run.
- Open from this: the Sony controllers and `VICTORY_KBM_PC` are not reported on; KDE, Hyprland and a start from
  Steam are not tried for the notification. Not taken and the user's to decide: 1ddfa86 (no `unshare` under
  Proton; the first thing to look at if a DualSense's light bar and triggers do nothing), the translator changes
  47f5223, 36df108, ca165e7 (new shader keys: a round of their own).
- 2026-12-02, later: research, counters, the texture passes on a thread of their own and the guard change. All of it
  is on `main` and pushed (the branch `pin-and-counters` is gone). `main`: 29.6 fps, 34.1 ms a frame at 9,742 draws,
  title textures 71 ms late on average where they were 1.6 s (`play-20261202-194149`); against the `main` before it
  (`play-20261202-150300`) the walk's frame time is the same and the drive's 1.3 ms more at 9,000 draws, which the
  user accepts as the price of textures on time.
- The user wants few measured runs for an item: two or three in all, no run for every small step (`AGENTS.md`, How a
  change goes, 7).
- Two research reports, read from source and the record, citations not checked line by line:
  `docs/RESEARCH-VICTORY-PERF.md` and `docs/RESEARCH-UNIFIED-MEMORY-STACK.md`. Both find the card the limit (busy
  98 %, a serial chain of about 12,000 small pieces a frame) and no single large gain for the mean frame; the memory
  layer costs hitches, not the mean.
- RADV's pipeline cache key is pinned (`RADV_BUILD_ID` in `setup.sh`); a Mesa rebuild kept the key and `warm` made
  nothing.
- The diagnostics run for the reports' open questions (`play-20261202-170019`, section 10 of
  `docs/ARCHITECTURE-PERF.md`; counters in 2fa6df9, `VICTORY_PAGE_AUDIT=1`, scopes with `VICTORY_PORT_TIMES=1` in the
  diagnostics build): of 1,986 pages on the card the CPU reached, the card had changed 8; pool 15's bouncing pages
  are first read (2,252 of 3,095), pool 7's first written (806 of 811); CPU reads of the card run at 27 MB/s plain
  and 437 MB/s streamed; placed copies and joints take 0.13 ms of card time a frame, clamp passes 0.57 ms.
- `docs/PLAN.md` is the one-screen overview of what is done and what is left; keep it current.
- Open, in order:
  1. Done and on `main`: a copy on the card beside a page's own memory (`docs/DESIGN-UM-COPIES.md`), and a page the
     card writes stays in RAM once the CPU came back to it. Three runs: the longest touch wait is 3.4 to 14.0 ms on
     average where 30.7 was; frame time at the same draws is unchanged (the 36.8 ms of one drive was variance).
     `written_to_shown` did not rise with them: the 68 ms of one run was a line taken in the game's menu (rule
     now in `AGENTS.md`); without such lines the runs read 23.5 to 45.9 ms, 33.0 before the copies.
  2. Resolved records are sized on the floor and dropped (0.1 to 0.67 ms a frame; section 10 of the record).
     Mesh draws as state-template executions are tried on the floor and dropped too (the game's runs are 2.25
     executions long, a template wins from 3.5). The title's compute queues on a host compute queue
     are dropped as well: the title's queues take turns 13 times a frame through value waits in its lists
     (`play-20261202-213857`), so little is left to overlap. The numbered plan is done; what is left is the
     "later" row and what was never measured (`docs/PLAN.md`).
  3. The drive's preparing, accepted by the user: 6.4 ms a frame against 4.3 before the texture thread. Tried and
     taken out (`docs/tried/stream-uploads.patch`, branch `stream-uploads`): a slot left alone while a
     DirectStorage request is on its way to its texture; 13 slots a frame, no figure of the frame moved. Not read:
     what the other 65 slots a frame that are uploaded before a write are.
  3b. The bursts of late textures on the drive are waves of host copies let go as the card fills to the textures'
     line. The trial with `VICTORY_TITLE_VRAM_MB=1536` failed (`play-20261202-221522`: 6 to 7 ms a frame more, the
     textures at their line again within the drive); do not repeat it.
  3c. What might be worth a look is in `docs/PLAN.md` ("Might be worth a look") and in issues 2 to 9 of the fork
     (label `investigate`), each with a brief for a person and the details for an agent. Nothing is in progress.
  3d. Upstream's second round (d044248 to 32b136e) is picked onto the branch `upstream-1202`, checked and run
     (`play-20261202-223930`, section 11 of the record): no figure moved, the two perf picks included; kept as
     upstream's. Not on `main` until the user says. 1ddfa86 (no `unshare` under Proton) is left for the user to
     decide.
  4. From before: pages refused in `move_batch` take the wave's budget again at every wave; moving takes 11 to 17 s
     of the residency thread in two minutes; waits for the shared reservation (121 in two minutes at the last trace).
  5. Clean-ups: the thread that makes pages ahead of a first touch (7c7e524, no gain measured), and the
     measurement-only fields of the `picked_textures` frame line.
  6. From other trees, undecided: `VICTORY_THIN_ORDER`, the early depth test (b97c80a), the launch guard (17d812f);
     upstream's FSR and interface plane work against ours (the `fsr-output` branch is still on the fork).
- Gotchas: `descriptor::tests::views_die_with_their_resource` crashes the whole test run and is skipped (cause not
  known). `victory-hle` has five failing tests that predate this session (three in `gameinput`, one in `net`, one in
  `xgamesave`), not looked into. The `fork` remote was renamed with the repository; the local folder is still
  `VIctory-xmem`. `local/cache/pipelines/` holds two key folders (7.8 GB each); the older one, `…b8fa4cd6e701b9c9`,
  can go. `run.conf` is the commented file of `run.conf.example`; the one before it is
  `local/run.conf.before-rdna-profile`. Documents the record names as `PERF-PLAN.md`, `RESEARCH-*.md` and
  `docs/reviews/` are in the history at 71955de.
