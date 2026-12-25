# Changelog

All notable changes to this project are documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to
[Semantic Versioning](https://semver.org/spec/v2.0.0.html).

Changes that alter solver results, such as algorithm or default changes, are
called out explicitly, because stored strategy libraries depend on them.

## [Unreleased]

## [0.1.0](https://github.com/brmnl/reisko/releases/tag/v0.1.0) - 2026-12-25

### Added

- *(cli)* iterate preflop and postflop with packs between the rounds ([#188](https://github.com/brmnl/reisko/pull/188))
- *(study)* re-solve the turn safely when a pack holds the values for it ([#184](https://github.com/brmnl/reisko/pull/184))
- *(player)* add rules for pots without a stored solution ([#159](https://github.com/brmnl/reisko/pull/159))
- *(study)* add node locking to the live solve ([#152](https://github.com/brmnl/reisko/pull/152))
- *(cli)* add the evaluate, range, report and sample commands ([#138](https://github.com/brmnl/reisko/pull/138))
- *(player)* play the decisions before the flop ([#133](https://github.com/brmnl/reisko/pull/133))
- *(study)* read position values from a pack ([#129](https://github.com/brmnl/reisko/pull/129))
- *(cli)* add the solve preflop command ([#163](https://github.com/brmnl/reisko/pull/163))
- *(player)* play the turn and the river from a live solve ([#125](https://github.com/brmnl/reisko/pull/125))
- *(study)* evaluate turn and river decisions with a live solve ([#123](https://github.com/brmnl/reisko/pull/123))
- *(player)* play a stored strategy with a seed and style profiles ([#122](https://github.com/brmnl/reisko/pull/122))
- *(job)* solve a flop of a job into the blocks of a pack ([#134](https://github.com/brmnl/reisko/pull/134))
- *(reisko)* add the umbrella crate, examples and a glossary ([#127](https://github.com/brmnl/reisko/pull/127))
- *(cli)* add the bench command ([#117](https://github.com/brmnl/reisko/pull/117))
- *(study)* add reports across flops and the spot sampler ([#119](https://github.com/brmnl/reisko/pull/119))
- *(study)* add range views with hand categories ([#116](https://github.com/brmnl/reisko/pull/116))
- *(study)* evaluate a decision against a stored solution ([#115](https://github.com/brmnl/reisko/pull/115))
- *(cli)* add the split and merge commands ([#114](https://github.com/brmnl/reisko/pull/114))
- *(preflop)* value stacks as prize equity with ICM ([#111](https://github.com/brmnl/reisko/pull/111))
- *(cli)* add the verify, inspect, coverage and diff commands ([#110](https://github.com/brmnl/reisko/pull/110))
- *(preflop)* add the multiway preflop solver ([#108](https://github.com/brmnl/reisko/pull/108))
- *(cli)* add the generate and resume commands ([#105](https://github.com/brmnl/reisko/pull/105))
- *(preflop)* add the heads-up preflop solver ([#104](https://github.com/brmnl/reisko/pull/104))
- *(cli)* add job files and the estimate command ([#103](https://github.com/brmnl/reisko/pull/103))
- *(preflop)* add the preflop betting tree ([#102](https://github.com/brmnl/reisko/pull/102))
- *(values)* add the position value interface and an equity model ([#101](https://github.com/brmnl/reisko/pull/101))
- *(cli)* add the solve command for single spots ([#90](https://github.com/brmnl/reisko/pull/90))
- *(reader)* add lookups in pack files ([#87](https://github.com/brmnl/reisko/pull/87))
- *(store)* add pack format, writer and parser ([#68](https://github.com/brmnl/reisko/pull/68))
- *(cards)* make the shuffles an optional feature ([#70](https://github.com/brmnl/reisko/pull/70))
- *(store)* add quantization of frequencies and values ([#65](https://github.com/brmnl/reisko/pull/65))
- *(pushfold)* add solver for 3 to 9 players ([#50](https://github.com/brmnl/reisko/pull/50))
- *(postflop)* support rake ([#47](https://github.com/brmnl/reisko/pull/47))
- *(pushfold)* add heads-up solver ([#46](https://github.com/brmnl/reisko/pull/46))
- *(postflop)* solve flop subgames and use several threads ([#45](https://github.com/brmnl/reisko/pull/45))
- *(postflop)* solve subgames that start on the turn ([#44](https://github.com/brmnl/reisko/pull/44))
- *(postflop)* add river subgame solver ([#43](https://github.com/brmnl/reisko/pull/43))
- *(pushfold)* add preflop equity table for the 169 hand classes ([#42](https://github.com/brmnl/reisko/pull/42))
- *(tree)* add betting tree builder for heads-up subgames ([#34](https://github.com/brmnl/reisko/pull/34))
- *(cfr)* add CFR engine and best response, validated on Kuhn poker ([#32](https://github.com/brmnl/reisko/pull/32))
- *(pushfold)* add ICM prize equity ([#31](https://github.com/brmnl/reisko/pull/31))
- *(eval)* add exact and Monte Carlo equity ([#21](https://github.com/brmnl/reisko/pull/21))
- *(ranges)* add range notation, weights and hand classes ([#20](https://github.com/brmnl/reisko/pull/20))
- *(eval)* add hand evaluator for 5, 6 and 7 cards ([#19](https://github.com/brmnl/reisko/pull/19))
- *(cards)* add suit isomorphism and canonical flops ([#18](https://github.com/brmnl/reisko/pull/18))
- *(cards)* add deck with seeded and secure shuffles ([#17](https://github.com/brmnl/reisko/pull/17))
- *(cards)* add card, rank and suit types ([#16](https://github.com/brmnl/reisko/pull/16))

### Fixed

- *(cfr)* bound the best response, make discounts exact and close input gaps ([#156](https://github.com/brmnl/reisko/pull/156))

### Other

- add an example job that the commands of the readme run on ([#171](https://github.com/brmnl/reisko/pull/171))
- *(job)* move the library job into its own crate ([#113](https://github.com/brmnl/reisko/pull/113))
- add benchmarks against the targets of the PRD ([#75](https://github.com/brmnl/reisko/pull/75))
- configure releases for the workspace ([#30](https://github.com/brmnl/reisko/pull/30))
- add decision records and roadmap ([#8](https://github.com/brmnl/reisko/pull/8))
- add repository essentials ([#5](https://github.com/brmnl/reisko/pull/5))
- Initial commit
