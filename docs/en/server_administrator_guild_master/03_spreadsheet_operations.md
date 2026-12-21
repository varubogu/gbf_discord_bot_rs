# Spreadsheet Operations (Server Administrator)

The bot uses Google Sheets to manage server-specific settings.
This page focuses on what server administrators handle (per-server / guild spreadsheets), and summarizes the minimum concepts and pitfalls.

## What to remember (minimum)

- **Global**: Data shared across all servers (managed by the bot operator).
- **Per-server (guild)**: Data for a specific Discord server (managed by server admins).

## Common tasks

### 1) Register a spreadsheet

- Tell the bot which spreadsheet to use.
- If it fails, re-check the URL/ID and the sharing settings (permissions).

### 2) Load a spreadsheet

- Apply spreadsheet → DB.
- Run this during initial setup and after changing settings.

### 3) Write back to a spreadsheet

- Export DB → spreadsheet (e.g., statistics).

### 4) Role sync (grant/revoke roles to match the member list)

- Prepare the "crew member list" (`guild_role_sync_members`) and "role settings" (`guild_role_sync_mappings`) sheets in the guild spreadsheet and register them in the `table_names` sheet.
- Member list columns: `discord_user_ids` (required; list multiple accounts with line breaks in the cell), `crew_key` (crew), `position_key` (position), `member_name` (display only).
- Role settings columns: `crew_key` / `position_key` (blank means "any"), `discord_role_id` (required), `description`.
- Convert each crew's own member sheet into the member list format with formulas such as `IMPORTRANGE` and `QUERY` (the bot never reads each crew's own sheet directly).
- Enter Discord IDs as **plain text** (numbers get rounded).
- Only roles listed in the role settings are managed. Members missing from the member list lose those roles.
- Use `/role_sync_preview` to review and `/role_sync_apply` to apply.
- Setting `action_type` of an event detail to `role_sync_preview` / `role_sync_apply` runs the sync automatically on the event schedule (results are posted to the admin notification channel, so register it with `/channel_register` beforehand).
- If an automatic apply would revoke more roles than the limit (default 10, server setting `ROLE_SYNC_MAX_REMOVALS`), it is aborted. Review the changes and run `/role_sync_apply` manually.

## Common failure points

- Forgetting to grant the service account **Editor** permission.
- Missing required sheet tabs or having incorrect sheet names.
- Forgetting to “load” after changing settings, so changes don’t apply.

## If you’re stuck

- First, confirm the sharing settings and the ID/URL you entered.
- Then, check the result message from the load command.
- If it still doesn’t resolve, ask the bot operator to check the logs.
