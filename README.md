# Game Editor for Teamfight Manager 2

Find a free agent, compare teammates and edit your roster without leaving your career. Open **Game Editor** from the top bar.

**v1.2** · Teamfight Manager 2 **v0.8.0** · Windows x64

English, Korean, Vietnamese and Japanese

![Player profile showing m4tt’s attributes, Skill Profile radar, champion mastery and contract](docs/images/player-profile.png)

## Installation

1. Close the game and back up your career. If you're updating, wait for `game_editor_performance.exe` to close and move the old `game_editor` folder out of `mods`.
2. Download **game_editor_v1.2_windows_x64.zip** from Releases. Copy the `game_editor` folder inside the ZIP into the game's `mods` folder.
3. Check that you have `mods/game_editor/mod.mod_info`. If you see two `game_editor` folders inside one another, move the inner one up a level.
4. Enable **Game Editor** in **Mods**, restart the game and load a career. Click **Game Editor** on the top bar.

Try a copy of your career first. **Apply** changes the career that's open. Save in the game when you're ready to keep the changes. The game can still pick up **S** to save and **Space** to advance while the editor is open.

## Scouting

Looking for a young free agent? Set **Max. age** to 20, turn **Free agents** on and click **Apply filters**. Click **Potential** to put the highest-rated prospects first across all pages. Pick a name to manage tags, use **>** to open the profile or keep a shortlist under **Lists**.

![Scouting results for 184 free agents aged 20 or younger, sorted by potential](docs/images/scouting.png)

## Comparing players

Switch the Skill Profile between **Core**, **Style** and **Positions**. Pick up to three teammates in **Comparison**. Select a violet heading to show that player on the radar. Open **Details** to see why a player's OVR and attribute average can differ. OVR uses eight core skills. **Attr. avg** includes all twelve attributes.

![Three teammates and the team average beside m4tt’s twelve attributes](docs/images/teammates.png)

## Editing a player

Open **Edit attributes** and enter a new value. The radar updates with the proposed value. Here, taking Judgment from 48 to 49 changes the average from 72.42 to 72.50 while OVR stays at 77.

![Review of a one-point increase to Judgment, with the original and proposed values side by side](docs/images/preview.png)

**Preview** lets you check the change before you apply it. **Cancel** keeps the draft and **Discard draft** clears it. You can undo the last supported edit while the player and values still match.

You can also edit traits, hidden stats, positions, champion mastery, communication and contract terms. For bonuses, check the amount and the conditions together. If a loan or the current agreement is unclear, the editor locks the affected changes.

## Bulk edits and presets

In **Scouting**, use **+** to check players across pages, then open **Bulk edit**. Use **Set value** to give everyone the same number or **Adjust by ±** to add or subtract from each player's own rating.

Here, adding five to Last Hitting takes khizha from 14 to 19 and Travel from 23 to 28. Leave the other attributes blank to keep them as they are. You can save the settings as a preset for another group.

![Bulk edit adding five points to Last Hitting for two free agents](docs/images/bulk-edit.png)

## Player tools

Open **Players → Details → Player tools** for training XP, trait gains, champion mastery gains and loss prevention. Eligible players also have options for age-related skill loss, a recorded retirement decision and contract extensions.

**Add 1 year once** extends the deal once. The recurring option adds a year now and another each time the player ages. Rules run for one player at a time and stop on reload or transfer. Stopping a rule keeps adjustments already made.

![Player rules for a signed player, including one-time and recurring contract extensions](docs/images/player-tools.png)

## Clubs, staff and transfers

Use **Club finder** in Player tools to narrow the list by region and league, then pick a club to open its management page.

![Club finder with region and league selectors above the team list](docs/images/club-finder.png)

From **Overview**, open **Staff**, **Teams** or **Transfers** to review a contract, check a roster or set up a move. **Economy** has separate previews for current wages and year-end renewals. You can also set weekly limits for eligible signings.

![Workspace with player, staff, team, transfer, economy and graphics controls next to the edit queue](docs/images/overview.png)

### Club finances

Check how much of your salary budget already goes to players and staff before making an offer. In this save, Rapid Storm has used 90.71% of its budget. The club’s sponsor grade and points are read-only.

![Rapid Storm’s salary headroom, recruitment budget and annual payroll](docs/images/club-finances.png)

## Strategy lab

Open **Overview → Strategy lab**. The planning tools leave your live draft, schedule and lineups alone.

### Picks and bans

Try a pick for either side, ban a champion or go back to an earlier turn. Selecting a move takes it and the replies after it off the board. Use **Champions** to try a smaller pool.

![Draft board after picking Ninja and Pole Warrior and banning Pyromancer](docs/images/draft-board.png)

### League and scrim planning

Try a different series length or number of rounds in **League planner**. **Scrim planner** compares five roles across two lineups without starting a match. **Player history** tracks profiles you open on different dates during the session.

![League planner showing five first-round pairings in a ten-team league](docs/images/league-planner.png)

### Match archive

Check completed league and playoff series with the winner listed first. **Replay refs** counts replay records in the game data. You can check the count here, but the archive does not play replays.

![Match archive with Rapid Storm’s 3–1 win over Kinetic Surge and the other completed series](docs/images/match-archive.png)

## Starting a new career

Choose your role first, then open **New Game rules** on the team selection screen. You can change the starting champion pool, patch frequency and patch intensity before starting the save.

![New Game rules with a random champion pool, rare patches and light patch intensity ready to apply](docs/images/new-game.png)

## Compatibility

The Windows build was tested in Teamfight Manager 2 under Wine. Native Windows testing is still pending. Let the graphics helper finish after you close the game before restarting or replacing the mod.

More on player rules, contracts and undo is in `docs/FOLLOWUP.md`. Build instructions are in `docs/BUILD.md`.

Game Editor by **Bl0rryFac3**. Thanks to **Team Samoyed** for Teamfight Manager 2 and the Stable SDK. Dependency notices are in `Third-party licenses`.
