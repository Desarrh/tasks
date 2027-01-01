# Tasks

**[⬇ Télécharger Tasks.exe](https://github.com/Desarrh/tasks/releases/latest/download/Tasks.exe)** · **[⬇ Download Tasks.exe](https://github.com/Desarrh/tasks/releases/latest/download/Tasks.exe)**

Part of [Copper](https://github.com/Desarrh/copper), a set of small Windows apps · [Tasks page with screenshots](https://github.com/Desarrh/copper/blob/main/docs/taches.md)

<p align="center"><img src="docs/capture.png" width="800" alt="Tasks"><br><sub>Wallpaper: David Revoy, CC BY 4.0, peppercarrot.com</sub></p>

A fast, local to-do app for Windows (formerly Tâches), written in Rust (egui, CPU rendering). Inspired by Microsoft To Do, with no account and no sync: everything stays in `%APPDATA%\Tasks\taches.json`. A single portable exe, no admin rights.

- **To Do basics**: My Day, Important, Planned, Tasks and your own lists (create, rename, reorder by drag or menu, pick an icon). Tasks have a title, note, due date, reminder, star and steps. Drag a task onto a list, My Day, Important or Planned; drag it onto another task to reorder.
- **Natural input** (French and English, see below): `beurre demain 18h #courses !` gives the title, due date and reminder, list (created if needed) and importance, with a live preview while you type. Understands `demain`, `lundi matin`, `dans 3 jours`, `18h30`, `avant le 12`, `3 déc`, `ce soir`, `x8` / `3 fois par semaine`…, and leaves ordinary words in the title.
- **Recurring tasks**: every day, weekdays, chosen weekdays ("every Monday and Thursday"), every N weeks, the 15th of the month, the last day of the month, "the first Monday of the month", every year, with an optional end date. Checking an occurrence creates the next one (a missed one never piles up: you get a single overdue task), and undoing it takes the next one back. Steps are unchecked in each new occurrence, and today's occurrence shows up in My Day. Type it (`pay rent every 1st of the month`, `standup every weekday 9am`, `payer le loyer tous les 1er du mois`, or `water plants every 3 days after completion` to count from the day you check it) or set it with the mouse: Repeat row in the task panel.
- **Several tasks at once**: Ctrl+click, Shift+click or Ctrl+A, then check, date, move or delete them together; Ctrl+Shift+D duplicates. Paste several lines to get one task per line. After `#`, Tab completes the name of an existing list.
- **Start date**: `change tyres starting March 15` (or `à partir du 15 mars`) keeps the task hidden until that day; hidden tasks wait in a folded section at the bottom of their list.
- **Quick add from anywhere**: Ctrl+Alt+N (adjustable) opens a small field over any app; Enter adds the task with the same natural input and preview, Esc closes it.
- **Undo everything**: Ctrl+Z and Ctrl+Shift+Z step back and forth through your changes; deleted tasks and lists wait 30 days in the trash.
- **Ding** when a task is done, with a small burst animation. A finished task stays in place 5 s with an Undo button before moving down.
- **Milestones**: steps unlocked one at a time (only the next one shows, with a progress bar; the last one completes the task), and **counter tasks** ("do it 8 times"): each press plays a rising note, a distinct final chime at 8/8, optional reset every day or every week for habits.
- **Pomodoro tab** (Ctrl+0): big countdown inside a filling ring, phase and cycle (Work 2/4), Start/Pause, Skip, Reset. Works without a task (free sessions are counted apart) or attached to one: 25/5 by default, long break every 4 cycles, all adjustable. When the PC is locked, asleep or unused for 5 minutes, the work timer pauses, then asks whether to keep or discard that time. Time spent is saved on the task. The timer shows in the window title and the tray icon tooltip; soft chime at the end of each phase.
- **Floating pomodoro widget**: the next task of My Day and a Complete button in a small always-on-top panel that never takes the focus and lets clicks through; the timer joins in only when you start a pomodoro or pick a task for it. Background opacity down to 0 %. Ctrl+Alt+T shows/hides it, Ctrl+Alt+W lets you move it and click Pause / Skip / Step done; it hides itself when an app is full screen. Shortcuts are adjustable in Settings → Widget (press the keys; conflicts are flagged). The widget follows the text size and corner radius of the Appearance tab.
- **Appearance**: dense three-column layout (views, schedule grouped by due date, details); dark, light or follow Windows; optional background image with adjustable glass opacity (Settings → Appearance, or Ctrl+K).
- **Overdue tasks** move to today in one click, web links in titles and notes are clickable, and the window works down to 340 points wide.
- **Smart My Day**: suggestions (overdue, due today, recently added, forgotten for a while) added with one key (1–9). My Day empties itself every night.
- **Updates** (v0.10): checks GitHub once a day, shows a small "v1.2.3" pill in the status bar and an "Update (v1.2.3)" entry in the notification-area menu; one click downloads, checks the SHA-256, replaces the exe and restarts. If the new version fails to start, the old one comes back. Settings → General or Appearance can turn the daily check off. Copper can update it too ("Update all"): the app saves and closes on its own, except while a pomodoro is running.
- **Reminders**: a small silent panel at the set time, with Complete, 10 min, 1 h and Tomorrow; it never takes the focus, waits until a full-screen app is closed, and catches up on what came due while the PC was asleep or off. The app keeps running in the notification area and can start with Windows.
- **Your file is never replaced by mistake**: if the task file cannot be read, Tasks writes nothing, says so, and offers the latest backups.
- **Daily backups**: before the first change of each day, the task file is copied to `%APPDATA%\Tasks\sauvegardes`; the last 14 copies are kept, and Ctrl+K "Restore a backup" brings one back. Export to Markdown, CSV or text from Ctrl+K.
- **Your hours**: choose what "morning", "evening" and a reminder without a time mean (Settings). The window reopens at its last size and place.
- **Keyboard**: Ctrl+N new task, Space check (counter +1), Shift+Space counter −1, ↑↓ move, Enter edit, Delete delete, Ctrl+Z undo, Ctrl+Shift+Z redo, Ctrl+D My Day, Ctrl+I important, Ctrl+T due date, Ctrl+P pomodoro, Ctrl+J suggestions, Ctrl+F search (fuzzy, accent-insensitive), Ctrl+1…9 views and lists, Ctrl+K command palette, F1 help.

## English

The interface is available in English and French. It follows your Windows regional format, then the display language; you can also pick one in Settings, or from the command palette (Ctrl+K, "Language").

With the English interface, natural input understands English too: `buy milk tomorrow 6pm #groceries !` gives the title "buy milk", a due date, a reminder at 6 PM, the list "groceries", and marks the task as important. It knows `today`, `tonight`, `monday`, `next week`, `in 3 days`, `in 2 hours`, `Dec 3`, `on the 12th`, `at 6:30 pm`, `8 times`… Numeric dates are read month/day. French words keep working.

## Sounds and command line

All sounds are synthesized in code (no files, no audio library). Volume and mute are in the settings.

`Tasks.exe --ajouter "beurre demain #courses"` adds a task (forwarded to the running instance). The command line can also list, edit, date, postpone, check, delete and restore tasks, and export them to Markdown, CSV or text (`--exporter md --vers tasks.md`), with JSON answers for scripts and AI assistants: see [docs/assistants.md](docs/assistants.md), or `Tasks.exe --aide`.

Build: `cargo build --release`. GPL-3.0-or-later license.
