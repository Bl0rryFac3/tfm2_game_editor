# Game Editor v1.0

Game Editor by **Bl0rryFac3** is an in-game scouting and career editor for single-player Teamfight Manager 2. This release targets **TFM2 v0.8.0 on Windows x64**.

## Install

1. Close the game and back up your career save.
2. Extract `game_editor_v1.0_windows_x64.zip` into the game's `mods` folder. The manifest should be at `mods/game_editor/mod.mod_info`.
3. Enable **Game Editor** in the game's **Mods** menu. Open your career and select **Game Editor** in the top bar.

## Search and scout

Open **Search → Players** and use **Filters** to combine age, potential, position, and free-agent status. Click **Potential** to rank the results highest first. Check players to save a shortlist or use them in a bulk edit.

![Game Editor scouting results sorted by potential](docs/interface-after-scouting.png)

The Potential column ranks the filtered player pool across all pages.

## Edit a player or roster

In **Players**, select a player to view attributes, traits, communication, positions, mastery, and contract details. The attribute table shows current and proposed values. Use **Restore size** or **Expand** beside the language selector when both sizes fit.

![Game Editor attribute table with the positions, communication, and contract summaries](docs/interface-after-player.png)

Choose an editing scope and use **Max all attributes** or **Set all to a value** to review a batch. Check the affected records and the value changes before selecting **Apply**. Save the career in TFM2 to keep the changes.

![Max All review showing twelve proposed attribute changes for one player](docs/interface-after-review.png)

## Compatibility and limits

- The editor supports English, Korean, Vietnamese, and Japanese. Some long labels may wrap.
- Economy adjusts existing signed weekly wages. The game handles future wage demands and renewals.
- The Graphics preset applies the game's existing display settings. Calendar simulation timing has not been measured for this release.
- For a source build, follow the instructions in `docs/BUILD.md`.

## Credits

- **Bl0rryFac3** for Game Editor.
- **Team Samoyed** for Teamfight Manager 2 and the official Stable SDK.
- Third-party Rust dependency credits and notices are in `Third-party licenses`.
