# 0015. Find by look: a local CLIP model in tract, downloaded on a click, ranked results over int8 vectors

- Date: 2026-11-30
- Status: Accepted

## Context

Milestone 17 adds searching by colour, by plain words, by a dropped picture, "More like this" and a duplicate
finder, over a library that may be encrypted. Everything must stay on the computer: no cloud service, nothing
fetched by itself, nothing personal sent. Words and pictures need a model that maps both into one vector space;
colours and near copies don't.

## Decision

- **The model: CLIP ViT-B/32** (OpenAI's `clip-vit-base-patch32`) as exported to ONNX in the Hugging Face repository
  `Xenova/clip-vit-base-patch32`, pinned at commit `6b7c523703ae26e39be4b03774966f8571c7f523`. Four files, pinned by
  size and SHA-256 in `crates/mezzotint-core/src/looks/model.rs` (`FILES`), about 300 MB in all:

  | File | Bytes | SHA-256 |
  |---|---|---|
  | `onnx/vision_model_fp16.onnx` | 176,080,659 | `35c4e0fb0aeee527dcde1693520b214a34424a786babd530f35366bad5844efd` |
  | `onnx/text_model_fp16.onnx` | 127,339,794 | `df587ffbf248bf20d44fa6e16adc5ebc27ead691860e5333dbdaab5fd6bf3f6e` |
  | `vocab.json` | 862,328 | `5047b556ce86ccaf6aa22b3ffccfc52d391ea4accdab9c2f2407da5b742d4363` |
  | `merges.txt` | 524,619 | `9fd691f7c8039210e0fced15865466c65820d09b63988b0174bfe25de299051a` |

  Addresses are `https://huggingface.co/Xenova/clip-vit-base-patch32/resolve/<commit>/<file>`.
- **Licences.** The repository's card (`README.md` at the pinned commit, front matter) says `license: mit` and
  `base_model: openai/clip-vit-base-patch32`. The weights are OpenAI's CLIP release; OpenAI's CLIP repository is
  under the MIT licence ("MIT License, Copyright (c) 2021 OpenAI", `LICENSE` at
  https://github.com/openai/CLIP/blob/main/LICENSE). MIT is compatible with Mezzotint's GPL-3.0-or-later, and the
  weights are data fetched at the owner's click, never bundled or redistributed by Mezzotint. The only copies in the
  repository are `vocab.json` and `merges.txt` as tokenizer test fixtures (`crates/mezzotint-core/tests/fixtures/
  looks/clip/`, MIT as above, with the notice in `LICENSE` beside them).
- **OpenAI's guidance, recorded as guidance.** The Hugging Face card of `openai/clip-vit-base-patch32` carries no
  licence tag, and OpenAI's model card (`model-card.md` in the CLIP repository, "Out-of-Scope Use Cases") says:
  "**Any** deployed use case of the model - whether commercial or not - is currently out of scope. Non-deployed use
  cases such as image search in a constrained environment, are also not recommended unless there is thorough
  in-domain testing of the model with a specific, fixed class taxonomy." It also puts surveillance and facial
  recognition always out of scope, and English only. This is advice, not a licence term: Mezzotint uses the model
  for one owner's private search over their own pictures, never to recognise people, and Help says the results are
  rankings that can be wrong. **Fallback:** if the OpenAI weights' terms are ever questioned, OpenCLIP's
  LAION-trained ViT-B/32 (MIT) is a drop-in: same tokenizer, same code, new pins.
- **The runtime: `tract-onnx` (=0.23.11), CPU only.** Pure Rust: no native library, no build-time download, one
  toolchain for dist. Not `ort`: it links a native onnxruntime fetched as prebuilt binaries at build time, several
  MB per platform, a second toolchain story.
- **fp16 files, converted to f32 at load.** The runtime gate (Task 1) loaded each export in tract on a Ryzen 5 5600X
  (release, one thread, under heavy load from other builds, so absolute times are pessimistic):

  | Export | Download | One picture | One text |
  |---|---|---|---|
  | 8-bit `*_quantized.onnx` | 154 MB | 5-9 s | 3-3.6 s |
  | 8-bit `vision_model_int8.onnx` | 89 MB (vision) | 4.7-11 s | - |
  | fp16, run as fp16 | 303 MB | 1.16 s | 214 ms |
  | **fp16, converted to f32 at load** | **303 MB** | **~170 ms** | **~112 ms** |
  | fp32 | 606 MB | 80 ms | 58 ms |

  tract's dynamic-quantized path (DynamicQuantizeLinear and MatMulInteger) is about 60 times slower than its f32
  path, so the 8-bit exports would make indexing 50k pictures take days. The fp16 files converted with tract's
  `f16_to_f32` transform give scores identical to the fp32 export at half its download; every export ranked "a red
  square" with the red picture first. tract needs `with_ignore_value_info(true)`: the export's value_info names a
  symbolic batch that won't unify with a fixed batch of one.
- **Tokenizer by hand.** CLIP's byte-level BPE over the pinned `vocab.json` and `merges.txt`, about 120 lines over
  the existing `regex` (no ftfy: text is whitespace-cleaned and lower-cased). Not the `tokenizers` crate: a large
  tree for one encode function. A snapshot of ids recorded at the gate pins it.
- **The download is an explicit click.** Only Settings' button fetches the model, never on start or by itself. One
  file at a time over `https` only (redirects too, at most 5, each hop through the private-network guard), only the
  pinned addresses, no cookies and the plain download user agent. Each file streams to `<file>.part`, is checked
  against its pinned size and SHA-256, then renamed into place; a mismatch or a stop deletes the `.part` and the next
  try starts that file over. `Model::load` checks every digest again and removes a damaged file, so Settings offers
  the download again. Files live in `<data>/mezzotint/models/clip-vit-b32/`.
- **Model files are plain.** Public weights; sealing 300 MB would only slow every load. Their presence says the
  feature was turned on, which Help states.
- **Vectors in the index.** Colours and vectors live in one `looks` table in Mezzotint's SQLCipher index, keyed by
  content-id file name, created if missing and never dropped by a schema bump.
- **Ranked results outside the query engine.** Look searches return a ranked list of pictures shown in the
  library-wide grid; they are not query fields (the query evaluator filters, it doesn't rank).
- **int8 vectors, brute-force search.** Vectors are stored as int8 (512 bytes each, 25 MB at 50k) and searched in
  memory by brute force: under the time budget, no ANN index to keep in step.
- **dHash for near copies.** The duplicate finder and "More like this" without the model use the existing dHash
  table; no second fingerprint.
- **Indexing and memory.** The indexer runs on two background threads (`looks::THREADS`): more would finish sooner
  but take the cores the window needs (`bench_50k_frame` scrolls with it running). A picture over 25 megapixels
  (`thumbs::BIG_PIXELS`, about 100 MB decoded, 400 MB at 100 MP) is decoded by one thread at a time, here and in
  near-copy hashing, so memory holds at most one big picture. Model memory is freed when idle: the indexer loads the
  picture tower only for a round that has pictures to look at and lets it go when the round ends (a dropped picture
  borrows it meanwhile, or loads one for that search alone); the words tower is loaded by the first words search
  and let go after two minutes without one. `bench_looks_rss` measures the app's memory with the picture tower
  loaded while indexing the 50k library: 217 MB before the model, 583 MB with it loaded, 1291 MB at peak over 90 s
  of indexing (1039 pictures) while the biggest gallery scrolls, under the 2048 MB limit `bench_play_rss` holds.
- **Rows of pictures that are gone.** A picture deleted, set aside or trashed with its gallery leaves the index, and
  its `looks` row is pruned (`prune_looks`) at the next indexer run and when the Trash's purge deletes pictures for good.
  Never while a custom galleries folder is unplugged: an empty listing must not wipe hours of looking.

## Consequences

- Turning the feature on costs a 300 MB download and roughly an hour of background work per 50k pictures.
- A new model means new pins and a new note here; the code paths stay the same.
- tract's int8 speed may improve; switching to the 154 MB 8-bit files then is a pin change measured against this
  table.
- Search results are only as good as CLIP: English words, general scenes, no promise about people.
