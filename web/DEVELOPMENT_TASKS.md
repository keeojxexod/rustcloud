# Rustcloud Web UI Development Tasks

This document contains development tasks for the missing web UI functionality. It is a planning document; it does not contain an implementation.

## Priority order

1. Trash management, because users need a safe recovery path after deletion.
2. Version history, because overwrite and delete operations can otherwise cause permanent data loss.
3. Share editing, because sharing settings cannot currently be changed after creation and some settings are not persisted correctly.

Each task should include frontend, backend contract, permission, WebSocket, accessibility, and automated test work where applicable.

---

## Task 1: Trash management in the web UI

### Goal

Give users a complete Trash experience instead of only a read-only list and an Empty trash button.

### Required functionality

- Display Trash entries with name, original path, type, size, and deletion date.
- Add a Restore action for a single file or folder.
- Add a Permanent delete action for a single entry with a confirmation dialog.
- Keep Empty trash with a clear confirmation dialog and a non-destructive Cancel path.
- Support bulk selection for restore and permanent delete if the backend supports it.
- Show progress and error states for each operation.
- Refresh the list after restore, permanent delete, and external changes.
- Show activity events for restore and permanent delete.
- Prevent actions that the authenticated user is not allowed to perform.
- Handle names containing Unicode, spaces, `#`, `%`, and other URL-sensitive characters.

### Backend contract to confirm

Use the existing Trash DAV API where possible:

- `PROPFIND /remote.php/dav/trashbin/{user}/trash/` for listing;
- `MOVE` for restore;
- `DELETE` for permanent deletion of one entry;
- `DELETE` on the Trash collection for Empty trash.

The implementation must verify that restore Destination paths stay inside the authenticated user's root and that entry names cannot traverse outside Trash.

### Acceptance criteria

1. A deleted file appears in Trash with the correct original path and deletion date.
2. Restore returns the file or folder to its original location and removes the Trash entry.
3. Restore to a collision follows an explicit Overwrite policy and never silently destroys data.
4. Permanent delete removes only the selected entry unless Empty trash is explicitly selected.
5. Empty trash Cancel changes nothing; Confirm removes all entries.
6. A recipient of someone else's read-only share cannot access or modify the owner's Trash.
7. The owner can restore/delete their own Trash entries.
8. UI and server state remain consistent after partial failures.
9. WebSocket notifications refresh Trash and related file listings.
10. Keyboard and screen-reader users can operate Restore, Permanent delete, and Empty trash.

### Tests required

- Trash list sorting and metadata.
- Restore file and restore folder.
- Restore with Unicode and URL-sensitive names.
- Restore collision with `Overwrite: F` and `Overwrite: T` according to the chosen policy.
- Single permanent delete and Empty trash.
- Cancel and confirmation behavior.
- Partial failure during bulk operations.
- Read-only recipient cannot restore, permanently delete, or empty the owner's Trash.
- Owner Trash operations do not expose owner data to recipients.
- Path traversal attempts in Trash entry and Destination values are rejected.
- Activity and WebSocket updates after every operation.

### Dependencies

- Confirm the exact restore Destination semantics in `src/trash.rs`.
- Confirm whether per-item permanent delete also purges associated versions.
- Add or adjust frontend API helpers instead of leaving Trash-only raw `fetch` calls inconsistent with the rest of the client.

---

## Task 2: Version history in the web UI

### Goal

Expose the existing versioning backend through a usable web interface so users can inspect, download, restore, and delete previous file versions.

### Required functionality

- Add a Versions section to the file Inspector and/or Details modal.
- List versions with timestamp, size, and a readable date/time.
- Download an individual version.
- Restore a selected version to the current file path.
- Permanently delete a selected version with confirmation.
- Show the maximum-version policy and behavior when old versions are evicted.
- Refresh version data after overwrite, restore, delete, and external changes.
- Show activity events for version restore and version deletion.
- Handle files with no versions with a clear empty state.
- Restrict version operations to users allowed to access the owning file.

### Backend contract to confirm

Use the existing Versions DAV API:

- list versions through `/remote.php/dav/versions/{user}/versions/{fileid}/`;
- download a version through the version timestamp URL;
- restore through the documented restore MOVE route;
- delete an individual version through DELETE.

Verify that file ID mapping remains correct after rename and that version paths cannot escape the user's storage root.

### Acceptance criteria

1. Overwriting a file creates a retrievable previous version.
2. Deleting a file preserves its version according to the current retention policy.
3. A user can list and download versions for their own file.
4. Restoring a version replaces the current content with the selected version and creates appropriate activity/audit information.
5. Deleting a version removes only that version.
6. A read-only recipient cannot list, restore, or delete the owner's versions.
7. Rename does not break version lookup.
8. Large numbers of versions do not cause unbounded UI rendering or server memory use.
9. UI and WebSocket state remain synchronized.

### Tests required

- Create, overwrite, list, download, restore, and delete versions.
- Restore the oldest and newest version.
- Restore when the current file has been renamed.
- Version retention/eviction at the configured maximum.
- No-version empty state.
- Read-only recipient access attempts.
- Cross-user file ID attempts.
- Path traversal attempts in version and restore URLs.
- Concurrent overwrite and restore operations.
- Activity and WebSocket updates.

### Dependencies

- Confirm version restore semantics in `src/versions.rs` and related DAV routes.
- Decide whether version restore creates a new version of the current content.
- Define how versions appear for files inside shares.

---

## Task 3: Edit existing shares

### Goal

Allow the share owner to change sharing settings after creation and make share creation/update behavior consistent between the web UI and the OCS backend.

### Required functionality

- Add an Edit action for existing user shares and public links.
- Edit permissions using the supported permission model.
- Edit password, expiration date, note, label, and Hide download where supported.
- Validate dates, passwords, permission values, and empty fields before submission.
- Use the existing `PUT /ocs/v2.php/apps/files_sharing/api/v1/shares/{id}` endpoint or the equivalent backend contract.
- Refresh the share list and recipient mounts after update.
- Show WebSocket-driven updates to affected clients.
- Prevent recipients from editing shares they do not own.
- Provide clear errors instead of silently ignoring unsupported fields.

### Backend contract fixes to include

1. Ensure password supplied during public-link creation is persisted, not discarded.
2. Ensure `PUT` updates password, expiration, note, label, permissions, and Hide download consistently.
3. Generate share URLs from the request Host and forwarded protocol instead of a hard-coded `127.0.0.1:8080` fallback.
4. Return correct OCS error metadata for HTTP errors.
5. Return file IDs in `item_source`/`file_source`, not share row IDs.
6. Enforce Hide download in download endpoints as well as in the public page UI.
7. Preserve Nextcloud-style OR semantics for nested shares when permissions are changed.

### Acceptance criteria

1. The owner can open an existing share and change its settings.
2. Changes are saved and returned by subsequent OCS GET requests.
3. Public link password changes take effect immediately.
4. Expiration changes take effect immediately for owner, recipient, and public visitors.
5. Permission changes immediately affect recipient read/write behavior.
6. Hide download changes are enforced by the server.
7. A recipient cannot edit or delete a share owned by somebody else.
8. Nested share permission changes do not remove rights granted by another covering share.
9. Shared URLs work through the actual host and HTTPS reverse proxy.
10. UI and server state remain consistent after partial failures.

### Tests required

- Create a public link with a password and verify it is enforced.
- Edit password, expiration, note, Hide download, and permissions.
- Edit a user share from edit to read-only and verify writes become 403.
- Edit a read-only share to edit and verify permitted writes succeed.
- Expire and re-enable a share according to the chosen product behavior.
- Attempt to edit another user's share and verify 403/404.
- Nested share permission union before and after editing.
- Public link access before and after password/expiration changes.
- Host/protocol correctness behind HTTPS and reverse proxy.
- OCS error envelope correctness.
- WebSocket refresh for owner and recipient.
- Read-only share editing attempts by the recipient.

### Dependencies

- Coordinate frontend changes with `src/shares.rs` and the OCS response contract.
- Add regression tests for password creation and share URL generation before relying on the new Edit UI.
- Decide whether fine-grained permissions, groups, email shares, and federated shares are separate follow-up tasks.

---

## Test review follow-up tasks

These tasks come from the isolated browser test run on port 8081. They are separate from the three feature tasks above.

### Task 4: Server path safety and client-relative paths

**Goal:** prevent filesystem path disclosure and make invalid API paths fail explicitly.

**Required work:**

- Return only paths relative to the authenticated user's DAV root in every client-facing API, including activity, Trash, versions, sharing, search, and WebDAV responses.
- Replace hard-coded filesystem path conversion in activity responses with user-root-relative conversion.
- Validate every path in `/api/download/zip`; reject traversal instead of silently skipping it and returning an empty successful archive.
- Add regression tests for absolute Windows paths, non-standard data directories, traversal, and mixed valid/invalid ZIP requests.

**Verification:** run the server tests and the `UP-16` and `ACT-03` browser scenarios on an isolated instance with a non-standard data directory.

### Task 5: Server public-link password persistence

**Goal:** persist a password supplied during public-link creation.

**Required work:**

- Hash and store the password in the public-link `INSERT`, not only in the later PUT update path.
- Preserve existing password update, removal, and public-page behavior.
- Return appropriate OCS errors for invalid input.

**Verification:** create a public link with a password, verify that the public page requires it, test wrong and correct passwords, and rerun `SH-10` and `SH-11`.

### Task 6: Server configurable public host and port

**Goal:** generate all public links from the server's configured public address instead of a hard-coded fallback.

**Required work:**

- Add server configuration for public host and port, including scheme/reverse-proxy handling where applicable.
- Use that configuration for share URLs and other absolute client-facing links.
- Do not hard-code `127.0.0.1:8080`; preserve correct behavior on non-default ports.

**Verification:** start an isolated server on a non-default port, verify generated links use that host and port, test reverse-proxy headers if supported, and rerun `SH-26`.

### Task 7: Frontend authenticated file download and open

**Goal:** make file download and non-image open work with the existing Basic authentication flow.

**Required work:**

- Use authenticated `fetch` and Blob/object URLs for downloads where direct navigation cannot carry Authorization.
- Provide an authenticated same-origin open route or another explicit secure mechanism for opening files in a new tab.
- Show a readable error instead of a canceled download when authentication or networking fails.

**Verification:** rerun `UP-09`, `PRE-06`, `UP-15`, and `PRE-10`, including direct download and new-tab open.

### Task 8: Frontend API error handling

**Goal:** make API failures visible, recoverable, and understandable to users.

**Required work:**

- Wrap API calls in explicit error handling with operation context and useful logging.
- Recover where safe, preserve previous valid state, and show a human-readable error with a retry action when recovery is not possible.
- For search failures, show a simple error and allow the user to search again; never present a failed request as an empty result.

**Verification:** simulate network failure for search and other representative API operations; verify no unhandled JavaScript errors and no false success/empty states.

### Task 9: Frontend settings persistence and corrupt storage recovery

**Goal:** preserve view and sorting preferences and tolerate damaged local storage.

**Required work:**

- Persist `viewMode` and `sortBy` in `localStorage` for now and restore them on startup.
- Parse `rc_tags` with a safe fallback instead of allowing invalid JSON to prevent startup.
- Add regression tests for reload persistence and malformed storage values.

**Verification:** rerun `SET-05`, `SET-06`, and `SET-11`.

### Task 10: WebSocket notification scoping

**Goal:** refresh only the current page when its data changes.

**Required work:**

- Shared sections refresh on relevant share notifications; unrelated notifications must not reload the current page.
- The server supports `notify_file_path` with user-relative paths and `files`/`trash`/`system` areas for clients that send `listen notify_file_paths`; legacy `notify_file`/`notify_file_id` clients remain supported.
- Do not reload Trash for an ordinary file change or a share-only change while Trash is open; refresh it for Trash-area events.

**Verification:** test share and ordinary file changes while Files, Trash, and Shared sections are open; verify that only the relevant current view refreshes. Covered by `WS-02`, `WS-04`, and the external-refresh part of `trash-e2e.mjs`.

### Accepted offline behavior

Offline mode intentionally disables editing because changes cannot be applied without a server connection. `WS-06` and the test scenario now assert this behavior; it is not a defect to fix.

---

## Backlog

### Task 11: Connect the web UI to a remote Nextcloud server

**Status:** deferred; no implementation requested.

**Goal:** allow the Rustcloud web UI to use a remote Nextcloud server instead of only the Rustcloud backend.

**Required work:**

- Add a configurable Nextcloud base URL and per-server authentication settings.
- Support servers installed at a subpath and generate absolute `Destination`, preview, download, and public-share URLs correctly.
- Choose and document a connection strategy: same-origin reverse proxy is preferred; direct cross-origin access requires an explicit CORS/proxy policy.
- Add adapters or explicit unsupported states for Rustcloud-specific endpoints: `/api/recent`, `/api/download/zip`, `/api/tags`, and the custom `/ws` notification protocol.
- Normalize Nextcloud OCS search, sharing, and activity responses where their shapes differ.
- Verify Basic auth with a Nextcloud app password and test CORS preflight requests for DAV/OCS methods and headers.
- Test core files, Trash restore/delete, sharing, search, previews, and external-change refresh against a real Nextcloud instance.

**Constraints:** do not change server source code as part of this backlog item without separate authorization.

### Task 12: Emulate Nextcloud Talk text messaging API

**Status:** deferred; backlog only, no implementation requested.

**Goal:** allow standard Nextcloud Talk Android/iOS clients to exchange text messages with Rustcloud, while the project's own web client uses the same server API.

**Required work:**

- Select a reference Android/iOS client and version, then document the minimal Talk-compatible OCS contract required for text messaging.
- Implement the required authentication, capabilities, conversation/participant, message history/send, and long-polling behavior in Rustcloud.
- Add a small Talk section to the existing web UI using the same server API.
- Verify the contract with actual Android/iOS clients and web end-to-end tests.

**Constraints:** do not implement the entire Talk application. Official Nextcloud web Talk, PHP Talk integration, calls, WebRTC, HPB, TURN, and signaling are out of scope. Do not start this task without separate authorization.

### Task 13: Isolate file history after trash and recreation with the same name

**Status:** deferred; backlog only, no implementation requested.

**Goal:** ensure that deleting a file to Trash and creating a new file with the same name does not attach the deleted file's per-file activity or versions to the new file.

**Required work:**

- Give each file creation a stable, unique identity instead of deriving identity only from its path.
- Preserve the deleted file's identity while it is in Trash and keep its history associated with that identity.
- Store and query versions and per-file activity by file identity rather than by path or a reusable path hash.
- Handle restore, rename, permanent delete, and creation of a replacement file without history leakage or data loss.
- Migrate existing database records and version files, or provide an explicit compatibility strategy for existing data.
- Add regression tests for create → Trash → recreate with the same name, restore, rename, and permanent deletion.

**Constraints:** do not implement this backlog item without separate authorization. Global activity may retain historical events; per-file activity and versions for a newly created file must be isolated.

---

## Definition of done for all tasks

For each task:

- frontend and backend behavior are covered by automated tests;
- positive, negative, permission, Unicode, collision, and failure scenarios are included;
- read-only recipient tests are included where the feature touches shared files;
- no unhandled JavaScript errors or unexpected HTTP errors remain;
- UI and server state are consistent after success and failure;
- WebSocket updates and activity events are verified;
- keyboard and screen-reader behavior is checked;
- test data is cleaned up;
- documentation and API contracts are updated.
