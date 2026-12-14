# Reading goals, rhythm and reading time

Code: `core/src/reading.rs`. C: `rc_reading_*` in `core/include/reader_core.h`. Android: `Core.reading*`.

**Principle:** goals are a mirror, not a judge. Nothing is ever lost, and nothing is ever sold to get it back.

## What is recorded

- **What gets recorded:** while a book is open and pages are being turned, the app adds the seconds read to this device's total for the day. The key is `time/<device>/<yyyy-mm-dd>/<book>`, and the value looks like `4620 h21:900 h22:600`: the total, plus the seconds for each hour of the day. Apps stop counting after about 2 minutes without a page turn, or when the app goes to the background. One call never records more than an hour.
- **Only daily totals, never session times:** they're enough for goals, the rhythm and statistics, and they say less about someone's day.
- **Late reading:** a reading day starts at 04:00 local time (`setting/day-start`), so late-night reading counts for the evening before.
- **Added by hand** (a paper book, a device without sync): stored under `time/manual/<date>/<book>`.
- **Reading time off:** `setting/reading-time` = `off` records nothing at all; hiding stats is a separate switch. **Delete reading history** removes every `time/` key, on every device, through sync.
- **Where it goes:** it travels only through the person's own sync storage, like reading positions. We receive nothing.
- **Not health data:** nothing links to Apple Health, Health Connect or "mindful minutes".

## Goals (all off until turned on)

| Key | Value | Meaning |
|---|---|---|
| `goal/time` | `week 60` or `day 20` | Minutes a week (the suggested default) or a day |
| `goal/days` | `4` | Reading days a week (1–7) |
| `goal/books` | `2026 24` | Books in a year; counts `status/<book>` = `finished yyyy-mm-dd` |
| `goal/rhythm` | `weeks` or `days` | Shows a rhythm. Weekly is suggested; a classic daily rhythm is offered too |
| `goal/rest-days` | `sat sun` | Up to 3 planned rest days a week |
| `goal/paused` | `2026-12-20 2027-01-06` | Holiday or illness: those days count as nothing |
| `setting/stats-hidden` | `1` | One switch hides goals, rhythm and statistics on every device |

A day counts as a reading day from 1 minute of reading.

## Rhythm rules

- **Daily:**
  - Rest days and paused days never count as missed.
  - Today is never missed until it is over.
  - **Two pause days a month** are used by themselves for missed days.
  - Only a third missed day in the same month starts a new rhythm.
  - The longest rhythm stays visible.
- **Weekly:**
  - A week counts when the weekly goals are met.
  - One missed week a quarter is forgiven; weeks that are fully paused count as nothing.
- **Totals:** reading days this year and total time never go down.

## Wording

The core's `message` is one calm line. It never mentions a missed day, a lost or broken anything, or "streak".

| Situation | Message |
|---|---|
| Weekly goal met | "Weekly goal reached." |
| Daily goal met | "Today's goal reached." |
| A pause day was used yesterday | "Yesterday was a pause day. Your rhythm continues." |
| A week without reading | "Welcome back. You've read on 212 days this year." |
| In progress | "This week: 40 of 60 minutes." / "Today: 5 of 20 minutes." / "This week: 2 of 4 reading days." |
| Paused | "Goals are paused." |
| Missed day | (nothing) |

## Notifications

- **Off by default.** The app never asks for permission at first launch.
- **Reminders the reader sets:** if they turn one on, they pick the time and the days. At most one a day, as a plain notification that respects Focus.
- **Never sent:** nothing about a missed day, a broken rhythm, or "you're about to lose".

## Summary JSON

`rc_reading_summary(sync, date, hour)` returns:

```json
{"hidden":false,"todaySeconds":600,"weekSeconds":2400,"weekDays":2,
 "goals":{"time":{"per":"week","minutes":60},"days":null,"books":null,"restDays":["sun"],"paused":null},
 "rhythm":{"per":"day","count":12,"longest":30,"pauseYesterday":false,"pausesLeft":2},
 "yearDays":212,"yearSeconds":540000,"booksFinished":9,"favouriteHour":21,
 "message":"This week: 40 of 60 minutes."}
```

`rhythm` is `null` when no rhythm is turned on.
