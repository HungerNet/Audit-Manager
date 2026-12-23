# Activity Manager for Calagopus

This extension lets superusers manage the panel's activity logs. It adds one admin page, **Activity Manager**, with the admin, server, team, and user logs.

- **Edit** the event, IP address, data, or time of an entry. The person an entry names cannot be changed.
- **Redact** IP addresses, single data fields, or all data.
- **Delete** entries one by one, by selection, or everything that matches a filter. A count is shown before anything happens.
- **Undo and restore.** Every change is kept with who made it, when, and an optional reason.
- **Pin** entries. The extension never deletes a pinned entry, and it keeps a copy if the panel's own retention removes it.
- **Export** the filtered entries as CSV or JSON.
- **Cleanup rules** delete old entries by event and age. They run every hour and can be previewed first.

## Who can use it

Only full administrators, meaning accounts with the admin switch turned on. An admin role is not enough, whatever permissions it has. Admin API keys and impersonated sessions are refused too, because the history has to name the person behind each change. The API enforces this on every route; hiding the page is only a convenience.

## What stays and what goes

| Action | Original kept | Can be undone |
| --- | --- | --- |
| Edit, delete | Yes | Yes |
| Redact, default | No, every stored copy is erased | No |
| Redact with "keep originals" | Yes | Yes |
| Cleanup rule, default | No | No |
| Cleanup rule with "keep restorable" | Yes | Yes |
| Purge from the history | No | No |

- Permanent redactions and purges ask you to confirm your sign-in again, on panel 1.3.0 and newer. Requests made with a superuser's own API key skip this, because a key has no sign-in to confirm.
- A purge leaves a note that it happened. Nothing removes these notes.
- Only the latest change to an entry can be undone, so later changes are never lost silently.
- A deleted entry cannot be restored once its server, team, or account is gone.
- The panel's admin log also records each action, with counts but no contents. That includes cleanup rules that run by themselves, which appear without a user.
- Backups and log files outside the extension are not touched by a redaction or purge.
- Uninstalling the extension and rolling back its migration deletes the history, pins, and rules.

## Panel versions

The extension works on panel 1.2.11 and newer, from the same archive. It is compiled into the panel, so the build adapts to the version it finds. Panels before 1.3.0 differ in three ways:

- There is no team log, because those panels have no teams. It appears after an upgrade to 1.3.0.
- Permanent redactions and purges are not confirmed with your password, because those panels have no such prompt. The dialog still warns that they cannot be undone.
- API keys cannot use the extension at all, not even a superuser's own.

## Package and install

The repository root is the extension archive root. Build the archive with:

```bash
python3 .github/package.py 1.0-alpha.1
```

Then install `dist/activity-manager-1.0-alpha.1.c7s.zip` through the Calagopus extension manager. The panel must satisfy the version in `Metadata.toml`.

On pushes to `main`, the release workflow compiles and tests the extension in the oldest supported panel, raises the version in `version.yaml`, builds the archive, and attaches it to a new GitHub release. Set `run: false` in `version.yaml` to push without a release.
