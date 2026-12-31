# Playtime Tray icons

The **length** of the ring shows the fraction of today's limit used. The **colour** indicates whether the warning or limit has been reached. Changing the warning time must leave the angle unchanged.

| 0% | 10% | 20% | 30% | 40% | 50% | 60% | 70% | 80% | 90% | 100% |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| ![No play](idle.svg) | ![10%](progress-10.svg) | ![20%](progress-20.svg) | ![30%](progress-30.svg) | ![40%](progress-40.svg) | ![50%](progress-50.svg) | ![60%](progress-60.svg) | ![70%](progress-70.svg) | ![80%](progress-80.svg) | ![90%](progress-90.svg) | ![Full](limit-reached.svg) |

## Rendering contract

The intermediate SVGs are visual references at ten percentage point intervals. They illustrate a 120-minute limit and a 20-minute advance warning. The live icon should draw fractional progress using [the base layer](progress-base.svg) so that other limits and warning preferences work too.

1. For zero time, use the idle icon. With a positive limit and some time played, divide elapsed seconds by limit seconds, clamped to 0 through 1.
2. On the 24 × 24 base, draw clockwise from twelve o'clock around (12, 12) with radius 10, width 2.5 and flat ends. Sweep 360° times the fraction. Flat ends prevent the tips from meeting early.
3. Use mint `#44e3ad` until the configured warning window. Switch to amber `#ffc14b` when remaining time is at most the warning lead time, if enabled. At or over the limit use the full coral icon `#ff656f`. Show the actual overage in the tooltip.
4. Redraw on each elapsed minute, on threshold crossings, changes to preferences, session end and local midnight. Keep the day's status visible after a game exits.

## Notification icons

The app embeds a 96 × 96 controller image in each notification. The full ring indicates the kind of alert. The tray continues to show proportional progress.

| Test | Advance warning | Limit reached |
| --- | --- | --- |
| ![Neutral](idle.svg) | ![Yellow](advance-warning.svg) | ![Red](limit-reached.svg) |

## Visual checks

With the example settings, 99 minutes should show a mint 297° arc and 100 minutes an amber 300° arc. Disabling the warning at 100 minutes should make that same 300° arc mint. At 120 minutes it becomes a full coral ring. At 128 minutes the tooltip should show eight minutes over.

Check 16, 22 and 32 pixels on both dark and light panels. Preserve the transparent corners and the dark backing behind the controller.
