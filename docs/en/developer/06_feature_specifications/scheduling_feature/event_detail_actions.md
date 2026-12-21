# Event Detail Actions

## Overview

This mechanism lets each row of the event schedule details (`event_schedule_details` / `guild_event_schedule_details`) specify "the action to execute at that date and time".
Event details used to be dedicated to message posting (`task_type = Notification`). By specifying an action type, processing other than notifications (e.g. role sync) can be executed in sync with event schedules.

For the scheduler common platform, see [../scheduling_feature.md](../scheduling_feature.md). For the global / guild merge specification of event notifications, see [event_schedule_notifications.md](event_schedule_notifications.md).

## Goals

- Automatically execute routine work anchored to event schedules (e.g. the start date of Unite and Fight) without specifying dates each time
- Absorb per-guild operational differences through **spreadsheet settings**, not code
- Allow actions to be added or changed per guild without affecting other guilds

## Design principles

### Actions are "chosen from building blocks the bot provides"

- Executable actions are limited to types implemented and verified in bot code
- Spreadsheets only choose "which action, when, and with which parameters"; they never describe the processing itself
- No generic workflow feature that chains multiple actions. A sequence of dependent steps is implemented as a single action

### Each action has a definable scope

Each action has a scope indicating whether it can be defined in the global and/or guild spreadsheet.

| Scope | Meaning | Example |
| --- | --- | --- |
| Both global and guild | Safe to run in common across all guilds | Notification |
| Guild only | Cannot work without guild-specific settings (such as role settings), or has a large impact when misconfigured | Role sync |

- If a guild-only action is defined in a global detail, `/gspread_global_load` validation fails and the data is not imported
- This structurally prevents accidents such as "writing one row in global changes roles in every guild"

## Action types

Add an `action_type` column to `event_schedule_details` / `guild_event_schedule_details`.

| `action_type` | Description | Scope | Generated task |
| --- | --- | --- | --- |
| `notification` (default) | Post a message (existing behavior) | global and guild | `task_type = 1: Notification` |
| `role_sync_preview` | Report the role sync diff to the admin notification channel (no Discord changes) | guild only | `task_type = 9: RoleSync` (mode: preview) |
| `role_sync_apply` | Execute role sync, then report and notify | guild only | `task_type = 9: RoleSync` (mode: apply) |

- Rows with an empty `action_type` are treated as `notification`, keeping compatibility with existing spreadsheets
- Unknown `action_type` values fail validation at import time
- For the role sync specification, see [../role_sync.md](../role_sync.md)

## Interpretation of existing columns

Existing columns are interpreted as follows depending on the action type.

| Column | `notification` | `role_sync_preview` | `role_sync_apply` |
| --- | --- | --- | --- |
| `start_day_relative` / `time` | Execution time | Execution time | Execution time |
| `message_text_id` | Post body | Unused (report text is defined by the bot) | Notification text sent to members after sync completes |
| `notification_channel_type` / `notification_channel_id` | Post destination | Unused (reports always go to the admin notification channel) | Destination of the completion notification |
| `reactions` | Reactions added to the post | Unused | Unused |

- The destination of admin reports is fixed to the admin notification channel (`channel_type = 5`) regardless of detail settings. Making it unchangeable from the sheet prevents diff reports from accidentally being posted to member-facing channels

## Global / guild merge

- Merge rules (same `id` is overridden by guild, `profile` joins events and details) are identical to [event_schedule_notifications.md](event_schedule_notifications.md)
- When a guild detail overrides a global detail with the same `id`, `action_type` is also overridden by the guild value
- For guild-only actions among merged rows, tasks are generated only for the guild that defined the row

## Schedule regeneration

- Regeneration targets tasks of all actions generated from event details (not only notifications)
- Initialization during regeneration is limited to "not-yet-executed (`pending`) tasks generated from event details"; tasks created by manual execution and executed tasks are not deleted
- Automatic regeneration after `/gspread_load` targets event-detail-derived tasks (`task_type = 1` and `task_type = 9`) of the executing guild
- Automatic regeneration after `/gspread_global_load` also targets both `task_type = 1` and `task_type = 9`, because guild role sync details join the global event schedules (`event_schedules`) by `profile` and must follow schedule changes
- Role sync tasks are generated even when the completion notification destination cannot be resolved; the report at execution time states that no notification was sent

## Constraints

- Executing an action must never affect anything other than the originating guild
- Tasks of guild-only actions reference only the originating guild's settings (channels, role settings, etc.)
- When adding a new action type, document its scope, interpretation of existing columns, and failure behavior here before implementing it

## Related

- [../scheduling_feature.md](../scheduling_feature.md)
- [event_schedule_notifications.md](event_schedule_notifications.md)
- [../role_sync.md](../role_sync.md)
- [../admin_notification.md](../admin_notification.md)
