# TFM2 v0.8.0 follow-up

## Editor changes

- **Adjust by (+/−)** adds a signed amount to each field's own current value in the selected scope. Results respect the bounds of each field and appear in the existing review before apply. Undo restores the original values.
- **Columns** in Search lets the user choose which comparison fields appear. Name and selection stay visible. Column preferences save with the career.
- **Choose team roster** in Players opens the team browser. Use Filters to narrow the region and select a team to show its roster. Switching teams clears the old roster's detail and selection.
- The calendar hook marks the roster index stale. The next editor request handles cache invalidation. With signing limits off, calendar ticks skip the editor state lock and transfer-event processing.
- **Economy → Save signing limits** stores an optional weekly minimum and maximum for completed signings and transfers. **Turn signing limits off** disables it. Save the career to keep the setting. Existing wages can be reviewed separately with the one-off salary preview.
- Communication shows numeric values in the Current column and puts the selected region's availability or learned status beside its editor controls.

## Remaining support and verification

| Request | TFM2 v0.8.0 finding |
| --- | --- |
| Salary limits and year-two inflation | The signing rule checks the live destination club and adjusts only the signed player's wage. It uses the editor transfer result and documented `TransferCompleted` events. Native and AI signing coverage still needs a live test. The SDK has no documented wage-demand or negotiation hook. The supplied disposable saves are year one, so inflation after year one still requires reproduction. |
| Player releases and staff movement | The game offers Release Player from the player-controlled roster. The documented forced-transfer SDK operation handles athletes and real clubs. Editor release and staff moves need an authoritative operation or evidence that the roster, lineups, contract history and finances stay consistent across save and reload. |
| Training, retirement, and active-career competition rules | The Stable SDK documents starting-option writes in the New Game scene. The management events are post-event notices and do not cover per-player training grants, retirement decisions, or active draft rule changes. |
| Spoilers and skips | The native options layout exposes Skip Set Feedback and a Ban/Pick Showcase display preference. A startup transition operation does not appear in the Stable SDK. |
| Quick selection and favorites | The native draft contains champion search and tier filters. The official draft hooks cover AI decisions. A real ban and pick are still needed to verify the native workflow. |
| Trait catalog | The v0.8 athlete localization identifies Aggressive Playstyle, Defensive Playstyle, Fight Joining, Lane Ganking, Jungle Invading, and Lane Bush Ambush under Player Traits. Nerves of Steel and Chatterbox have separate Nature descriptions. The editor exposes the five previously mapped labels. A candidate Lane Bush Ambush field passed the editor readback but did not show in the native profile after save and reload. The build omits that mapping. |
| In-game testing | Full trait and communication round trips, all screen and language combinations, and equal-save calendar timing comparisons remain outstanding. |

The build passed 53 automated tests, including contract readback and idempotent wage adjustment for a matching completed transfer event. In Wine, the signing limit of 111,111 remained active after restarting the game and loading the disposable career. A free agent signed to Abyss Stalkers through Game Editor appeared at exactly 111,111 per week in Search. The disable control changed the status to Off. Restore size and Expand both worked in the same session.

The new picker opened the 14-player Abyss Stalkers roster. A −5 preview affected only Albis and produced 12 bounded attribute changes. Apply updated the player, and the undo fixture restored the original values. The live scouting table hid Positions and moved the remaining columns left. In Communication, Max selected added Europe at 100 for 13lue while China stayed at 100. Remove learned region cleared Europe again. These two changes were verified with in-session readback. With the editor closed, the calendar advanced to the next news stop. This smoke test establishes normal progression through that step and provides no enabled-versus-disabled timing measurement.

## Development branch after v1.1

- In Players, choose a team roster to display the team list alongside its players. Select a different club to switch rosters.
- In Staff, select a contracted staff member and use Transfer to review a change of club. The edit preserves contract terms and rejects a stale contract, a same-club move, and unresolved offers. Career save/reload, staff assignments, and payroll still need live verification.
- The draft favorites implementation saves champion-search terms and cycles through them in the native ban/pick search field. Registering the controls and updating the filtered results still need a live draft test.
- Native Hide Results hides the scores of unwatched matches. TFM2 presents entrance and ban/pick showcase as a combined setting.

### Disposable career checks on TFM2 v0.8.0

The combined sidebar showed 15 players for Abyss Stalkers. Clicking Adamant Ronin directly in the same sidebar replaced the player list with its 11 players and highlighted that club.

The staff transfer review showed one affected record for 369, from Avalanche Giants to Abyss Stalkers. After Apply and Refresh, the staff list and detail header both showed Abyss Stalkers. The role still read HeadCoach. This check covers the current session. Save/reload and both clubs' payroll and coaching assignments still require verification.

### End contract and persistence

Under Players or Staff, select a signed record and open Contracts → End contract. Review the club-to-free-agent change before Apply. The server checks the full contract again and rejects unresolved recruitment or transfer offers. This edit changes the contract directly. Native severance, lineup reassignment, and club payroll side effects still need independent checks.

In the disposable v0.8.0 career, coach 369 retained the move to Abyss Stalkers after a full restart. The editor then released 369 and player 13lue from that club. After saving, restarting TFM2, and loading the career, both appeared under Free agents. The Windows x64 build passed, alongside 56 automated tests covering the editor and configuration helper.

### Negotiation actions

Choose a player in Transfers, then choose **Accept pending offer**, **Clear negotiation cooldown**, or **Apply wage limits to offer**. Review the proposed changes and apply them. These actions target the current club's existing requests for that player. Wage limits use the weekly bounds saved in Economy and apply to the latest waiting salary offer. The game processes the resulting negotiation on its own schedule.

The Windows x64 release build succeeded and 58 automated tests passed. Fixtures cover rival clubs, previous offer rounds, unchanged incentives, and a missing wage policy. Native processing of an edited offer and save/reload persistence still need a live check.
