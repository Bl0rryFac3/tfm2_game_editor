# Game Editor v1.1

Game Editor by **Bl0rryFac3** is an in-game scouting and career editor for Teamfight Manager 2. This release targets **TFM2 v0.8.0 on Windows x64**.

## Install

1. Close the game and back up your career save.
2. Extract `game_editor_v1.1_windows_x64.zip` into the game's `mods` folder. The manifest should be at `mods/game_editor/mod.mod_info`.
3. Enable **Game Editor** in the game's **Mods** menu. Open your career and select **Game Editor** in the top bar.

## Search and scout

Open **Search → Players** and use **Filters** to combine age, potential, position, and free-agent status. Click **Potential** to rank the results highest first. Use **Columns** to choose the values shown. Check players to save a shortlist or use them in a bulk edit.

![Game Editor scouting results sorted by potential](docs/interface-after-scouting.png)

The Potential column ranks the filtered player pool across all pages.

## Edit a player or roster

In **Players**, select a player to view attributes, traits, communication, positions, mastery, and contract details. The attribute table shows current and proposed values. Use **Restore size** or **Expand** beside the language selector when both sizes fit.

![Game Editor attribute table with the positions, communication, and contract summaries](docs/interface-after-player.png)

Use **Choose team roster** to jump to a club's players. Choose an editing scope and use **Max all attributes**, **Set all to a value**, or **Adjust by (+/−)** to review a batch. Check the affected records and the value changes before selecting **Apply**. Save the career in TFM2 to keep the changes.

![Max All review showing twelve proposed attribute changes for one player](docs/interface-after-review.png)

## Salary limits

Open **Economy** to preview one-time changes to existing weekly wages. For an ongoing rule, enter a weekly minimum, a maximum, or both, then select **Save signing limits** and save the career. **Turn signing limits off** disables the rule.

## Compatibility and limits

- The editor supports English, Korean, Vietnamese, and Japanese. Some long labels may wrap.
- The signing limit was verified for a free agent signed through Game Editor. Native and AI signing coverage still needs live verification. The game handles wage demands during negotiations.
- The Traits view supports the mapped tendencies. Lane Bush Ambush remains unavailable.
- The Graphics preset applies the game's existing display settings. Calendar simulation timing has not been measured for this release.
- For a source build, follow the instructions in `docs/BUILD.md`.

## Credits

- **Bl0rryFac3** for Game Editor.
- **Team Samoyed** for Teamfight Manager 2 and the official Stable SDK.
- Third-party Rust dependency credits and notices are in `Third-party licenses`.
