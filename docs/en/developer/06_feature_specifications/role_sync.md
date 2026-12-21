# Role Sync

## Overview

This feature declaratively syncs the roles of members in a Discord server based on the "crew member list" and "role settings" defined in the guild spreadsheet.
The spreadsheet is the single source of truth; for roles the bot manages, it computes and applies the diff of grants and revocations.

It supports both automatic execution via event detail actions ([scheduling_feature/event_detail_actions.md](scheduling_feature/event_detail_actions.md)) and manual execution via commands.

## Goals

- Eliminate manual role changes caused by members joining, leaving, moving between crews, or changing positions
- Support, without special handling, operations where multiple crews share one Discord server
- Prevent mass role revocation caused by misconfiguration or import failures, even in unattended runs

## Core concepts

### A Discord server and a crew are not one-to-one

One Discord server (guild) may host multiple crews.
The crew is treated as **one attribute of a member (`crew_key`)**; spreadsheets and guild settings are not split per crew.
A single-crew guild can leave `crew_key` empty and works with the same mechanism as multi-crew guilds.

### Managed roles

- Only roles appearing in the "role settings" sheet are managed by the bot
- The bot never grants or revokes roles outside the managed set
- This avoids affecting manually operated roles or roles of other bots

## Responsibility boundary

| Scope | Owner | Description |
| --- | --- | --- |
| Each crew's member management sheet → "crew member list" in the guild spreadsheet | Each crew (spreadsheet side) | Convert each crew's own format into the normalized form using formulas (`IMPORTRANGE` / `QUERY`, etc.) or GAS |
| Guild spreadsheet → PostgreSQL → Discord | The bot (common to all guilds) | Import the normalized form, validate, compute the diff, apply roles, report |

- The bot does not read each crew's member management sheet directly. All per-crew format differences are absorbed by conversion on the spreadsheet side
- The bot uses the computed values at the time it reads the "crew member list" and "role settings". Freshness of values from external references such as `IMPORTRANGE` is the responsibility of each crew's operation

## Spreadsheet definitions (guild spreadsheet)

Both are registered in the `table_names` sheet with `table_io = in`. The sheets do not have a `guild_id` column; it is fixed to the executing guild at import time (same as existing guild tables).

- Row IDs are assigned by the DB and are not kept in the sheet, so no ID write-back happens on formula-generated rows
- Discord IDs are long and get rounded when treated as numbers, so ID columns must be entered as plain text. A rounded role ID aborts the sync as "not found in the server"; a rounded user ID is reported as a warning ("invalid format" or "not in the server")
- Neither table is imported from the global spreadsheet

### Crew member list (`guild_role_sync_members`)

| Column | Required | Description |
| --- | --- | --- |
| `discord_user_ids` | yes | Discord user IDs. If one person has multiple accounts, multiple IDs can be written with line breaks in the cell |
| `crew_key` | | Key representing the crew (e.g. `A`, `B`). Empty for single-crew guilds |
| `position_key` | | Key representing the position (e.g. `leader`, `sub_leader`, `member`) |
| `member_name` | | Display name. Used only in report messages, never for matching |

- One row represents one crew member
- Line breaks are the canonical separator for `discord_user_ids`; commas and whitespace are also accepted
- If the same user ID appears in multiple rows, the union of roles derived from each row is granted

### Role settings (`guild_role_sync_mappings`)

| Column | Required | Description |
| --- | --- | --- |
| `crew_key` | | Target crew. Empty means "all crews" |
| `position_key` | | Target position. Empty means "all positions" |
| `discord_role_id` | yes | Discord role ID to grant |
| `description` | | Description (unused by the program) |

Matching rules:

- When a member list row **matches every non-empty column** of a role settings row, that role is to be granted
- A row with both `crew_key` and `position_key` empty is a role granted to "everyone on the member list" (e.g. a crew member role)

Example (two crews sharing a server):

| crew_key | position_key | discord_role_id | Meaning |
| --- | --- | --- | --- |
| | | Member role | Everyone on the member list |
| A | | Crew A role | Members of crew A |
| B | | Crew B role | Members of crew B |
| | leader | Leader role | Leader of either crew |
| A | leader | Crew A leader role | Leader of crew A only |

## Diff computation

1. The set of `discord_role_id` values in the role settings is the managed role set
2. For each member list row, determine roles to grant via the matching rules and assign them to every user ID in the row (union for duplicated IDs)
3. For every guild member, compute:
   - Grant: roles that "should be held" but are not currently held
   - Revoke: "currently held managed roles" not included in the roles that should be held
4. Members not on the member list "should hold" nothing, so all managed roles they hold are revoked
5. Bot accounts are excluded from the diff

With these rules, leaving (removed from the member list), moving between crews (`crew_key` change), and position changes are reflected correctly without special handling.

## Validation and abort conditions

Validate before making any change to Discord, and abort the whole sync (no partial application) if any of the following holds.

| Condition | Reason |
| --- | --- |
| Role settings are empty | Possible failure to load settings |
| Member list is empty | Prevent revoking every member's managed roles on import failure |
| Some `crew_key` in role settings has zero members in the member list | Prevent revoking everyone in one crew when only that crew's data import failed |
| `discord_role_id` does not exist in the guild | Prevent misconfiguration or mixing in role IDs from other guilds |
| `discord_role_id` is `@everyone`, an integration-managed role, or at or above the bot's highest role | Roles the bot cannot or should not manage |
| Number of revocations exceeds the guild-configured limit | Changes with mass revocation must be confirmed via manual execution |

The following do not abort; the affected parts are skipped and reported as warnings.

- Rows with empty `discord_user_ids`
- Invalid user ID format
- Users on the member list who are not in the guild

## Execution modes

| Mode | Discord changes | Report destination | Member notification |
| --- | --- | --- | --- |
| preview | none | Admin notification channel | none |
| apply | yes | Admin notification channel | On success, post the event detail's `message_text_id` to the specified channel |

The table above applies to scheduled execution. Results of manual execution (commands) are returned to the invoker as the command response; they are not posted to the admin notification channel and members are not notified.

- In both modes, only the "crew member list" and "role settings" are read from the guild spreadsheet at execution time and saved to PostgreSQL before computing the diff (no full import as in `/gspread_load`)
- apply recomputes the diff at execution time. The diff from preview is neither stored nor reused
- In scheduled execution, if the admin notification channel (`channel_type = 5`) is not configured, neither preview nor apply runs and the task is recorded as failed. This is stricter than the general admin notification policy (warn log only and continue) so that results of unattended role changes can always be reviewed by a person
- When aborted by validation, members are not notified and the abort reason is reported to the admin notification channel

### Example operation (Unite and Fight)

| Timing | Action | Description |
| --- | --- | --- |
| 2 weeks before start | `notification` | Schedule confirmation message to members |
| 2 days before start | `role_sync_preview` | Report the diff to admins, giving a chance to fix the sheet |
| 1 day before start | `role_sync_apply` | After applying roles, ask members to check their roles |

## Manual execution

- Users with the `gbf_bot_control` role can run `/role_sync_preview` and `/role_sync_apply`
- Performs the same import and validation as automatic execution, except that the revocation limit is not enforced (preview shows a warning when the limit would be exceeded)
- Serves as the means to review and execute when automatic execution was aborted because the revocation limit was exceeded

## Execution model (scheduled)

- To avoid holding the dispatch cycle's transaction for a long time, the task is committed as `running` in a separate transaction and then executed in the background
- On completion it is updated to `succeeded` / `succeeded_with_warning` / `failed` depending on the result (an abort is `failed`)

## Applying changes

- Grants and revocations are performed per member, recording in the Discord audit log a reason indicating sync by the bot
- Discord API rate limits are shared across the whole bot, so changes are applied sequentially at fixed intervals so as not to starve normal features in other guilds
- If applying to some members fails, the rest continue; the failures are reported and the task becomes `succeeded_with_warning`
- At most one role sync runs per guild at a time; a sync started while another is running is not executed

## Data model

| Table | Schema | Role |
| --- | --- | --- |
| `guild_role_sync_members` | `guild_master` | Imported crew member list (with guild_id) |
| `guild_role_sync_mappings` | `guild_master` | Imported role settings (with guild_id) |
| `scheduled_task_role_syncs` | `worker` | Task details for `task_type = 9: RoleSync` (target guild, mode, originating event detail) |

- Import replaces all rows per guild, within a single transaction
- The revocation limit is configured with the `guild_environments` key `ROLE_SYNC_MAX_REMOVALS`; when unset or invalid, the default of 10 is used

## Prerequisites

- The bot has the "Manage Roles" permission, and the bot's role is above the managed roles
- Server Members Intent is enabled in the Discord Developer Portal (required to fetch all guild members)
- The guild spreadsheet is shared with the service account (see [spreadsheet_integration.md](spreadsheet_integration.md))

## Preventing impact on other guilds

- `guild_id` is never read from the spreadsheet; it is fixed to the executing guild
- Role sync is a guild-only action and cannot be defined from the global spreadsheet
- Target roles are limited to those existing in that guild and registered in role settings
- Failures and aborts are contained per guild and do not cascade to other guilds' task execution
- Changes are applied at intervals so that one guild does not exhaust the bot-wide rate limit

## Related

- [scheduling_feature/event_detail_actions.md](scheduling_feature/event_detail_actions.md)
- [spreadsheet_integration.md](spreadsheet_integration.md)
- [admin_notification.md](admin_notification.md)
- [scheduling_feature.md](scheduling_feature.md)
