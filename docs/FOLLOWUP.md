# TFM2 v0.8.0 follow-up

## Editor changes

- **Adjust by (+/−)** adds a signed amount to each field's own current value in the selected scope. Results respect the bounds of each field and appear in the existing review before apply. Undo restores the original values.
- **Columns** in Search lets the user choose which comparison fields appear. Name and selection stay visible. Column preferences save with the career.
- **Choose team roster** in Players opens the team browser. Use Filters to narrow the region and select a team to show its roster. Switching teams clears the old roster's detail and selection.
- The calendar hook marks the roster index stale. The next editor request handles cache invalidation, so calendar ticks no longer acquire the editor state lock or clear the cache directly.

## Remaining support and verification

| Request | TFM2 v0.8.0 finding |
| --- | --- |
| Salary limits and year-two inflation | The Stable SDK exposes completed signings alongside the existing contract edit operations. It has no documented wage-demand or negotiation hook. The supplied disposable saves are year one, so inflation after year one still requires reproduction. |
| Player releases and staff movement | The documented forced-transfer operation handles athletes and real clubs. Release and staff moves need an authoritative operation or evidence that the roster, lineups, contract history and finances stay consistent across save and reload. |
| Training, retirement, and active-career competition rules | The Stable SDK documents starting-option writes in the New Game scene. The management events are post-event notices and do not cover per-player training grants, retirement decisions, or active draft rule changes. |
| Spoilers and skips | The native options layout exposes Skip Set Feedback and a Ban/Pick Showcase display preference. A startup transition operation does not appear in the Stable SDK. |
| Quick selection and favorites | The native draft contains champion search and tier filters. The official draft hooks cover AI decisions. A real ban and pick are still needed to verify the native workflow. |
| Trait catalog | The v0.8 athlete localization identifies Aggressive Playstyle, Defensive Playstyle, Fight Joining, Lane Ganking, Jungle Invading, and Lane Bush Ambush under Player Traits. Nerves of Steel and Chatterbox have separate Nature descriptions. The editor exposes the five previously mapped labels. Lane Bush Ambush still needs its save field verified against the native profile. |
| In-game testing | Full trait and communication round trips, all screen and language combinations, and equal-save calendar timing comparisons remain outstanding. |

The Windows build passed 52 automated tests. In Wine, the new picker opened the 14-player Abyss Stalkers roster. A −5 preview affected only Albis and produced 12 bounded attribute changes. Apply updated the player, and the undo fixture restored the original values. The live scouting table hid Positions and moved the remaining columns left. With the editor closed, the calendar advanced from Thursday at 09:30 to the next news stop at 09:40. This smoke test establishes normal progression through that step and provides no enabled-versus-disabled timing measurement.
