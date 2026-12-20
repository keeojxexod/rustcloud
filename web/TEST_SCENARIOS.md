# Rustcloud Web UI Test Scenarios

## 1. Scope

This document describes the functional, regression, integration, security, and responsive test scenarios for the Rustcloud web UI served by `rustcloud`.

The main application is a Svelte 5 + Vite SPA in `web/src`. It uses WebDAV, OCS, and the custom endpoints `/api/recent`, `/api/download/zip`, `/api/tags`, and `/ws`.

All scenarios below are test specifications. They are not claims that every scenario has already passed.

## 2. Test data and environment

Prepare an isolated test area with the following data:

- an owner account and at least one recipient account;
- an empty folder;
- a nested folder tree;
- zero-byte, small, 1 MB, and 50+ MB files;
- JPG, PNG, GIF, and SVG images;
- TXT, MD, PDF, DOCX, and XLSX documents;
- ZIP, RAR, and 7Z archives;
- names containing spaces, Cyrillic, emoji, `#`, `%`, `?`, quotes, and HTML-like text;
- duplicate file names in different folders;
- a read-only user share, an edit user share, and public links;
- an expired share and a password-protected share;
- a file with several versions and a file in Trash.

Use unique test names with a prefix such as `webqa_` and clean up all created files, folders, shares, tags, and trash entries after each run.

Recommended environments:

- desktop Chrome and Edge at 1440x900;
- mobile Chrome at 390x844;
- light and dark themes;
- Modern and Classic skins;
- online and simulated offline/WebSocket failure;
- HTTP and, when available, HTTPS through a reverse proxy.

## 3. General pass criteria

A test passes only when all of the following are true:

1. The UI state and server state agree.
2. No unhandled JavaScript exception occurs.
3. No unexpected 4xx or 5xx response occurs.
4. Optimistic UI changes are rolled back when the server rejects an operation.
5. Authorization is enforced by the server, not only by hidden buttons.
6. Test artifacts are removed after the test.

## 4. Authentication and session

| ID | Steps | Expected result |
|---|---|---|
| AUTH-01 | Sign in with valid credentials. | Login succeeds, `#/files` opens, and the root listing is loaded. |
| AUTH-02 | Sign in with a wrong password. | A clear error is shown, the button returns to `Sign in`, and no session is stored. |
| AUTH-03 | Submit empty username/password fields. | Browser required-field validation prevents the request. |
| AUTH-04 | Sign in with a nonexistent user. | A controlled authentication error is shown; the form does not hang. |
| AUTH-05 | Sign in and reload the page. | The session and current hash route are preserved. |
| AUTH-06 | Sign in and select `Sign out`. | The login form appears and `rc_user`/`rc_auth` are removed. |
| AUTH-07 | After logout, attempt an old authenticated request. | The server returns 401 and no private data is returned. |
| AUTH-08 | Sign in with a password containing UTF-8 and special characters. | UTF-8 Basic authentication works correctly. |
| AUTH-09 | Try username case/whitespace variants. | Behavior is deterministic and does not authenticate as an unintended user. |
| AUTH-10 | Open two tabs for different users. | Data, tags, and caches do not leak between accounts. |
| AUTH-11 | Expire credentials during an active session. | The UI shows a controlled 401/re-login state instead of an infinite loading state. |
| AUTH-12 | Inspect localStorage after logout. | Session data and user-specific private caches are removed according to the privacy policy. |

## 5. Navigation and hash routing

| ID | Steps | Expected result |
|---|---|---|
| NAV-01 | Click the Rustcloud logo or `Go to Home`. | `All files` and the root folder open. |
| NAV-02 | Open a nested folder. | Breadcrumbs show every level and the URL contains `#/files/...`. |
| NAV-03 | Click an upper breadcrumb. | The corresponding parent folder opens. |
| NAV-04 | Open a deep link containing encoded folder names. | The correct folder opens after authentication. |
| NAV-05 | Use browser Back and Forward. | Route and content are restored without duplicates. |
| NAV-06 | Open an unknown hash. | A safe fallback to `All files` is used without a JS error. |
| NAV-07 | Reload inside a nested folder. | The current folder is preserved. |
| NAV-08 | Open an empty folder and press Backspace. | The parent folder opens. |
| NAV-09 | Open direct links to Recent, Favorites, Tags, Shared with me, and Trash. | Each section opens correctly. |
| NAV-10 | Open `#/activity` without a visible Sidebar item. | Activity is either available in the Sidebar or the direct route is explicitly documented as unsupported. |
| NAV-11 | Open a deep link while logged out, then sign in. | The requested route is restored or the behavior is explicitly specified. |

## 6. FileList, FileGrid, sorting, and filters

| ID | Steps | Expected result |
|---|---|---|
| LIST-01 | Compare the rendered rows with PROPFIND Depth 1. | The item count matches and the collection self-entry is not shown. |
| LIST-02 | Switch between List and Grid. | Both views contain the same items. |
| LIST-03 | Sort by Name ascending/descending. | Folders remain first and sorting is case-insensitive. |
| LIST-04 | Sort by Size ascending/descending. | Sizes are sorted numerically, not lexicographically. |
| LIST-05 | Sort by Modified ascending/descending. | Dates, including missing dates, are handled correctly. |
| LIST-06 | Use the column header and sort menu together. | Both controls show the same sort state. |
| LIST-07 | Apply the Images filter. | Only image files are shown; folders are hidden. |
| LIST-08 | Apply the Documents filter. | Only supported document extensions are shown. |
| LIST-09 | Apply the Archives filter. | Only archive files are shown. |
| LIST-10 | Combine type, date, size, and status filters. | Filters compose correctly; Reset filters restores all items. |
| LIST-11 | Test files at 1 MB and 50 MB boundaries. | Boundary behavior matches the documented `<1 MB` and `>=50 MB` rules. |
| LIST-12 | Test Today, 7 days, and 30 days filters. | Files at date boundaries are included correctly. |
| LIST-13 | Open a folder containing more than 150 items. | List batches load by 150 without duplicates or omissions. |
| LIST-14 | Open Grid with long file names. | Names are truncated and the full name is available in a tooltip. |
| LIST-15 | Open an empty folder and an empty filtered result. | The correct empty state is shown. |
| LIST-16 | Display files smaller than 1 KB. | Size formatting follows one explicitly documented rule. |
| LIST-17 | Test zero quota and unlimited quota. | The quota bar does not retain stale nonzero values. |

## 7. Selection and keyboard shortcuts

| ID | Steps | Expected result |
|---|---|---|
| SEL-01 | Click a row. | The item is selected for the Inspector. |
| SEL-02 | Ctrl/Cmd+click items. | Items are added to or removed from multi-selection. |
| SEL-03 | Shift+click after sorting/filtering. | The range is based on the path anchor, not a stale index. |
| SEL-04 | Press Ctrl/Cmd+A. | Only currently displayed/filtered items are selected. |
| SEL-05 | Use header Select all after filtering. | Checkbox state matches the current list. |
| SEL-06 | Press Escape with a selection. | Selection is cleared. |
| SEL-07 | Drag a marquee with a mouse. | Intersecting items are selected; buttons and inputs are not activated. |
| SEL-08 | Attempt marquee selection on touch. | Marquee selection is not activated. |
| SEL-09 | Use ArrowUp/ArrowDown in List. | Focus moves sequentially. |
| SEL-10 | Use arrow keys in Grid. | Focus moves correctly across rows and columns. |
| SEL-11 | Use Shift+Arrow keys. | The selection range expands correctly. |
| SEL-12 | Press Space. | The focused item's checkbox toggles. |
| SEL-13 | Press F2. | Inline rename opens for the selected item. |
| SEL-14 | Press Enter. | A folder opens; a file opens in Lightbox or a new tab. |
| SEL-15 | Use Ctrl+X and Ctrl+V in another folder. | The move completes and source/destination listings update. |
| SEL-16 | Use the selection action bar for one and multiple items. | Download, Move, and Delete work correctly; Share is limited appropriately. |
| SEL-17 | Open an input or modal and press global shortcuts. | Global shortcuts do not fire. |
| SEL-18 | Refresh the list through WebSocket while items are selected. | Selection cannot cause actions on incorrect paths. |

## 8. Create, rename, move, and delete

| ID | Steps | Expected result |
|---|---|---|
| CRUD-01 | Create a folder with New folder and Enter. | The folder is created and the listing/toast update. |
| CRUD-02 | Open New folder and press Escape. | Creation is cancelled and no folder is created. |
| CRUD-03 | Submit an empty folder name. | Validation is shown or the documented fallback is used. |
| CRUD-04 | Create a folder with an existing name. | The server error is shown and no silent duplicate is created. |
| CRUD-05 | Rename with F2 and Enter. | MOVE succeeds and the new path is displayed. |
| CRUD-06 | Rename and press Escape. | The old name is preserved. |
| CRUD-07 | Rename and trigger blur. | The rename is applied once, without a duplicate MOVE. |
| CRUD-08 | Rename from the Inspector. | The original file extension is preserved. |
| CRUD-09 | Rename to an existing destination name. | `Overwrite: F` produces an error and optimistic UI rolls back. |
| CRUD-10 | Rename with Unicode and spaces. | URL encoding and the physical rename are correct. |
| CRUD-11 | Cut and paste into the same folder. | No unnecessary MOVE occurs. |
| CRUD-12 | Paste into a destination with a name collision. | No overwrite occurs and the user receives an error. |
| CRUD-13 | Bulk delete. | Selected items move to Trash and partial failures are reported. |
| CRUD-14 | Delete and click Undo within six seconds. | The server DELETE is not executed and the item remains. |
| CRUD-15 | Delete and click Undo after server deletion has started. | UI and server do not diverge; Undo is disabled or a real restore occurs. |
| CRUD-16 | Bulk delete with partial failure. | Successful items are deleted, failed items remain, and errors are visible. |
| CRUD-17 | Drag and drop a nested folder tree. | The complete directory structure is preserved. |
| CRUD-18 | Simulate an MKCOL failure during drag and drop. | The error is not silently swallowed. |

### Detailed scenarios for CRUD-01 through CRUD-08

These scenarios expand the summary rows above into executable test specifications. Use a unique test folder and verify both the browser state and the server state.

#### CRUD-01 — Create a folder with Enter

**Preconditions:** The user is signed in and is viewing an empty test folder. The proposed folder name is unique.

**Steps:**

1. Click `New` and then `New folder`.
2. Confirm that the inline folder-name input is focused and contains the default value.
3. Replace the value with `webqa_create_<timestamp>`.
4. Press Enter once.
5. Wait for the folder row and the success toast.
6. Inspect the network request and the server folder listing.

**Expected result:**

- Exactly one MKCOL request is sent for the new folder.
- The server returns a successful creation response.
- The new folder appears once in the current listing.
- The success toast names the created folder.
- The current URL and selected folder context remain valid.
- No duplicate folder or duplicate request appears.

**Cleanup:** Delete the test folder and remove any resulting Trash entry.

#### CRUD-02 — Cancel folder creation with Escape

**Preconditions:** The user is in a test folder and no folder with the default name exists.

**Steps:**

1. Click `New` and then `New folder`.
2. Confirm that the inline input is visible.
3. Press Escape once.
4. Wait for the inline editor to close.
5. Check the folder listing and network log.

**Expected result:**

- No MKCOL request is sent.
- No folder is created, including a folder named `New folder`.
- The inline editor closes without a success toast.
- The loading indicator does not remain stuck.
- Existing files and folders are unchanged.

**Regression note:** This scenario must fail if Escape currently commits the folder instead of cancelling it.

#### CRUD-03 — Submit an empty folder name

Run both variants and record which product contract is selected before automation.

**Steps for variant A — Enter:**

1. Open the New folder editor.
2. Clear the input completely.
3. Press Enter.

**Steps for variant B — blur:**

1. Open the New folder editor.
2. Clear the input completely.
3. Click outside the editor.

**Expected result for variant A — validation contract:**

- A validation message is shown.
- No MKCOL request is sent and no folder is created.

**Expected result for variant B — fallback contract:**

- Exactly one folder named `New folder` is created.
- No request is sent with an empty path.
- Repeating the action does not silently create additional duplicates without an error.

**Verification:** Check both the UI and the server listing. The test must not accept a silent empty-name request or an unexplained mixture of validation and fallback behavior.

#### CRUD-04 — Create a folder with a duplicate name

**Preconditions:** `webqa_duplicate` already exists in the current parent folder. A second parent folder is available for the positive control.

**Steps:**

1. Attempt to create `webqa_duplicate` again in the original parent.
2. Observe the response, toast, and listing.
3. Create `webqa_duplicate` in the second parent folder.

**Expected result:**

- The duplicate creation in the original parent returns a non-success response.
- A visible error is shown and the original folder remains unchanged.
- No silent second copy is created in the same parent.
- The same name is allowed in the different parent folder.
- The error does not leave the UI in a permanent busy state.

**Cleanup:** Remove both test folders and their Trash entries.

#### CRUD-05 — Rename with F2 and Enter

**Preconditions:** A test file and a test folder exist in the current folder. Their contents and structure are known.

**Steps for a file:**

1. Select `webqa_rename.txt` and press F2.
2. Confirm that the inline input contains the current name.
3. Replace it with `webqa_renamed.txt` and press Enter once.
4. Wait for the listing and Inspector to update.
5. Inspect the MOVE request and server paths.

**Steps for a folder:**

1. Select `webqa_rename_folder` and press F2.
2. Rename it to `webqa_renamed_folder` and press Enter.
3. Open the renamed folder and verify its contents.

**Expected result:**

- Exactly one MOVE request is sent with the correct source and Destination.
- `Overwrite: F` is used and the destination does not exist.
- The server returns a successful response.
- The old path disappears and the new path appears once.
- File content or folder children are preserved.
- The Inspector and Activity view refer to the renamed item correctly.

**Cleanup:** Delete the renamed test items and clean up Trash.

#### CRUD-06 — Cancel rename with Escape

**Preconditions:** A known test file exists with its original content.

**Steps:**

1. Select the file and press F2.
2. Change the input to `webqa_should_not_exist.txt`.
3. Press Escape once.
4. Wait for the editor to close.
5. Check the listing, network log, and file content.

**Expected result:**

- No MOVE request is sent.
- The original name and path remain unchanged.
- `webqa_should_not_exist.txt` is not created.
- The file content is unchanged.
- No success toast or stale renamed selection is shown.

#### CRUD-07 — Commit rename on blur without duplicate requests

**Preconditions:** A known test file exists and the browser network log can be inspected.

**Steps:**

1. Select the file and press F2.
2. Change the name to `webqa_blur_renamed.txt`.
3. Click outside the input to trigger blur.
4. Wait for the operation to finish.
5. Count MOVE requests and verify the server path.

**Expected result:**

- Blur commits the rename exactly once.
- Only one MOVE request is sent; Enter followed by blur must not produce a second request.
- The new name is present on the server and in the UI.
- No rollback or error toast appears after a successful request.
- A second blur with an unchanged name sends no additional request.

#### CRUD-08 — Rename from the Inspector and preserve the extension

**Preconditions:** The following test files exist: `webqa_note.txt` and `webqa_archive.tar.gz`. A test folder also exists.

**Steps for a normal file:**

1. Select `webqa_note.txt`.
2. Click the file name in the Inspector to start editing.
3. Change only the stem to `webqa_note_renamed`.
4. Commit with Enter and then verify blur does not repeat the operation.

**Steps for a multi-extension file:**

1. Select `webqa_archive.tar.gz`.
2. Edit the stem according to the Inspector behavior and commit.
3. Verify the resulting name and content.

**Steps for a folder:**

1. Select the test folder and rename it from the Inspector.
2. Commit and verify the folder and its children.

**Expected result:**

- `webqa_note.txt` becomes `webqa_note_renamed.txt`.
- For the multi-extension file, the Inspector's last-extension rule is applied consistently; the expected result is `webqa_archive.tar_renamed.gz` if only the final `.gz` suffix is preserved.
- File content remains unchanged.
- A folder has no artificial extension added.
- Only one MOVE request is sent per committed rename.

**Cleanup:** Delete all renamed test items and clean up Trash.

## 9. Upload and download

| ID | Steps | Expected result |
|---|---|---|
| UP-01 | Upload one file through New. | PUT succeeds, progress reaches 100%, and the file appears. |
| UP-02 | Upload several files. | Queue states are correct and files upload sequentially. |
| UP-03 | Upload a zero-byte file. | The file is created and its size is displayed correctly. |
| UP-04 | Upload a file with a Unicode name. | The PUT URL is encoded correctly. |
| UP-05 | Upload a file with an existing name. | Overwrite behavior is explicit and data is not silently lost. |
| UP-06 | Drag and drop several files. | All files are uploaded to the current folder. |
| UP-07 | Drag and drop a nested folder. | Directory structure is preserved. |
| UP-08 | Interrupt a large upload. | An error is shown; cancel/retry/resume behavior is tested when implemented. |
| UP-09 | Download one file in a fresh authenticated session. | The correct file downloads, not a 401 page. |
| UP-10 | Download one folder. | A valid ZIP archive is produced. |
| UP-11 | Download multiple files. | The ZIP contains all selected files. |
| UP-12 | Download names containing Unicode and spaces. | Archive entry names are correct. |
| UP-13 | Download a folder containing an empty subfolder. | Empty-folder behavior is valid and documented. |
| UP-14 | Download after filtering. | Only selected visible items are included. |
| UP-15 | Open a non-image file. | An authenticated file URL opens, not an unauthorized 401 response. |
| UP-16 | Call the ZIP API with `../` or an absolute path. | The request is rejected and no path outside the user root is accessed. |
| UP-17 | Cancel, pause, and retry an upload. | These functions are tested after implementation; they are not currently available. |

## 10. Preview and Lightbox

| ID | Steps | Expected result |
|---|---|---|
| PRE-01 | Open JPG/PNG files. | Authorized thumbnails load correctly. |
| PRE-02 | Double-click an image. | Lightbox opens with the image and `n / N` counter. |
| PRE-03 | Use ArrowRight/ArrowLeft. | Images change and wrap around correctly. |
| PRE-04 | Start Slideshow and Pause. | Images advance every three seconds and Pause stops them. |
| PRE-05 | Press Escape. | Lightbox closes. |
| PRE-06 | Download from Lightbox. | The current image downloads. |
| PRE-07 | Open a photo with EXIF orientation. | Orientation is displayed correctly. |
| PRE-08 | Simulate preview 404 or an unsupported format. | A safe fallback appears without a JS error or source-file disclosure. |
| PRE-09 | Open an SVG containing potentially dangerous content. | Script does not execute in the application origin. |
| PRE-10 | Open video/audio files. | A safe fallback or player is shown; missing media preview is explicitly identified. |

## 11. Search, Recent, Favorites, and Tags

| ID | Steps | Expected result |
|---|---|---|
| SRCH-01 | Enter a query in Topbar search. | A debounced OCS search runs. |
| SRCH-02 | Clear the query. | Live results are not requested; Quick jump/Recent remains available. |
| SRCH-03 | Use ArrowUp/ArrowDown and Enter in search results. | The correct result is selected. |
| SRCH-04 | Open the full results list. | All results are shown with pagination. |
| SRCH-05 | Search more than 100 results. | Cursor pagination has no duplicates or omissions. |
| SRCH-06 | Select a search result. | Its parent folder opens and the item is highlighted. |
| SRCH-07 | Search for duplicate names in different folders. | The correct result is selected, not merely the first matching name. |
| SRCH-08 | Combine numeric `mtime` with the date filter. | No `getTime()` TypeError occurs. |
| SRCH-09 | Search during a 401/network failure. | An error is shown instead of a misleading empty result. |
| REC-01 | Open Recent. | Files are sorted by modification time descending and nested files are included. |
| REC-02 | Check Recent limits and hidden directories. | Limits are respected and system directories are skipped. |
| FAV-01 | Toggle Favorite. | `oc:favorite` is persisted through PROPPATCH. |
| FAV-02 | Open Favorites. | Only favorite items are shown. |
| FAV-03 | Favorite a file in a nested folder. | It appears in Favorites or the limitation is explicitly documented. |
| TAG-01 | Add a tag from Details or Inspector. | The tag is saved locally and on the server. |
| TAG-02 | Remove a tag. | It is removed from both stores. |
| TAG-03 | Simulate a server tag failure. | The UI does not silently claim success. |
| TAG-04 | Rename a tagged file. | The tag follows the file or is handled according to a documented policy. |
| TAG-05 | Delete a tagged file. | No phantom tag remains for a nonexistent path. |
| TAG-06 | Open Tags and select a tag. | Counts and filtering are correct. |
| TAG-07 | Sign in as a different user in the same browser. | Tags do not leak between users. |

## 12. Sharing

| ID | Steps | Expected result |
|---|---|---|
| SH-01 | Open Share from the context menu, Inspector, or selection bar. | The modal opens for the correct item. |
| SH-02 | Create a View only public link. | The link is created with read-only permissions. |
| SH-03 | Create a Can edit public link. | The link is created with edit/upload permissions. |
| SH-04 | Open Active links. | Links show token and permission information. |
| SH-05 | Copy a link. | The copied URL is reachable and uses the correct Host and protocol. |
| SH-06 | Open a public link. | The public page shows the correct file or folder. |
| SH-07 | Navigate a public folder. | Breadcrumbs and nested files work. |
| SH-08 | Download a public file. | The file downloads without owner credentials. |
| SH-09 | Download a public folder as ZIP. | The archive is valid. |
| SH-10 | Create a link with a password. | The password is persisted and enforced. |
| SH-11 | Use wrong and correct passwords on the public page. | Wrong password shows the entry form; correct password opens the share. |
| SH-12 | Set an expiration date. | The link works before expiry and is inaccessible afterwards. |
| SH-13 | Set a note. | The note is saved and returned by OCS. |
| SH-14 | Enable Hide download. | Download UI and download endpoints follow the documented policy. |
| SH-15 | Delete a public link. | It disappears from the list and the public URL stops working. |
| SH-16 | Search for share recipients. | Exact and regular user results are returned correctly. |
| SH-17 | Share with a user. | The recipient sees the mount and Shared with me updates. |
| SH-18 | Use a read-only user share. | Read works; PUT, DELETE, and MKCOL return 403. |
| SH-19 | Use an edit user share. | Permitted operations succeed. |
| SH-20 | Create nested shares. | Permissions are combined with OR and no duplicate mount is created. |
| SH-21 | Create colliding share names such as `test` and `test (2)`. | Both shares work without errors. |
| SH-22 | Delete a user share. | The recipient mount disappears and WebSocket refresh occurs. |
| SH-23 | Edit an existing share. | Password, expiry, permissions, note, and Hide download can be changed; this requires the planned Share editing feature. |
| SH-24 | Open Share for multiple selected items. | Either all items are shared or the action is disabled with an explanation. |
| SH-25 | Share a file whose name contains HTML/script text. | The public page escapes the name and does not execute it. |
| SH-26 | Open the app through HTTPS/reverse proxy. | Shared URLs use the correct scheme and Host, not a hard-coded localhost URL. |

## 13. Trash, Versions, and Activity

| ID | Steps | Expected result |
|---|---|---|
| TR-01 | Delete a file. | It appears in Trash with the correct deletion date. |
| TR-02 | Open Trash. | Newest deleted items appear first. |
| TR-03 | Restore an item. | After the planned Trash UI is implemented, the item returns to its original location. |
| TR-04 | Permanently delete one item. | After the planned feature is implemented, only that item is removed. |
| TR-05 | Choose Cancel in Empty trash. | Nothing is deleted. |
| TR-06 | Confirm Empty trash. | All Trash entries are removed. |
| TR-07 | Open Trash entries with `#`, `%`, and Unicode names. | Listing and actions work without broken links. |
| TR-08 | Delete a file through a share. | The file goes to the owner's Trash, not the recipient's Trash. |
| VER-01 | Overwrite a file. | The previous content is saved as a version. |
| VER-02 | Use the Versions DAV API. | List, download, delete, and restore work. |
| VER-03 | Open version history in the web UI. | After the planned feature is implemented, versions can be browsed, downloaded, restored, and deleted. |
| ACT-01 | Perform create, rename, delete, share, and restore operations. | Global Activity contains the events. |
| ACT-02 | Open per-file Activity. | Inspector/Details shows events for the correct file ID. |
| ACT-03 | Inspect activity dates and paths. | Dates are correct and absolute filesystem paths are not exposed. |
| ACT-04 | Check the Activity Sidebar entry. | The entry is either enabled or its absence is explicitly documented. |

## 14. Settings and appearance

| ID | Steps | Expected result |
|---|---|---|
| SET-01 | Open General, Appearance, Files, and About tabs. | All tabs switch correctly. |
| SET-02 | Switch Light/Dark. | The theme applies and persists after reload. |
| SET-03 | Switch Modern/Classic. | The skin applies and persists. |
| SET-04 | Choose an accent color. | The accent applies consistently to all components. |
| SET-05 | Set the default view mode. | List/Grid persists after reload. |
| SET-06 | Set the default sort. | Sort preferences persist after reload. |
| SET-07 | Enable Always show checkboxes. | The checkbox column remains visible. |
| SET-08 | Check System theme. | After implementation, it follows `prefers-color-scheme`. |
| SET-09 | Check Language. | A real language switch exists or the static English label is explicitly identified as a limitation. |
| SET-10 | Press Escape and Tab inside Settings. | Escape closes the dialog and focus is contained. |
| SET-11 | Corrupt `rc_tags` in localStorage. | The application does not crash during JSON parsing. |

## 15. WebSocket, offline, and errors

| ID | Steps | Expected result |
|---|---|---|
| WS-01 | Sign in. | WebSocket connects, authenticates, and receives `authenticated`. |
| WS-02 | Change a file outside the browser. | `notify_file` refreshes the current folder after the debounce interval. |
| WS-03 | Create/rename while a notification arrives. | The directory is not reloaded in the middle of input. |
| WS-04 | Create/delete a share. | Shared sections refresh only when they are current; notifications for unrelated sections do not reload the current page. |
| WS-05 | Close the WebSocket. | The reconnecting banner appears after five seconds. |
| WS-06 | Simulate offline while REST remains available. | Offline mode intentionally blocks editing until the connection returns; the UI must not report successful changes. |
| WS-07 | Restore the WebSocket. | Reconnect occurs without duplicate sockets. |
| WS-08 | Restart the server. | The client reconnects and reloads current data. |
| WS-09 | Upload while offline. | A network error is shown instead of false success. |

## 16. Responsive and accessibility

| ID | Steps | Expected result |
|---|---|---|
| RESP-01 | Open the app at 390x844 after login. | The Inspector does not block the main UI. |
| RESP-02 | Open and close the mobile Sidebar. | Navigation works and the drawer closes correctly. |
| RESP-03 | Open mobile Search. | The dialog opens and Recent/Search work. |
| RESP-04 | Close the desktop Inspector. | There is a working way to reopen it. |
| RESP-05 | Open modals on a small screen. | Max height, internal scrolling, backdrop, and close controls work. |
| RESP-06 | Use only the keyboard. | All primary actions are reachable. |
| RESP-07 | Use the context menu by keyboard. | Arrow keys, Escape, Enter, and menu semantics work. |
| RESP-08 | Inspect Toasts with a screen reader. | Live region/role and readable dismissal are present. |
| RESP-09 | Inspect Lightbox and SearchDialog semantics. | Dialog role, label, and focus management are present. |
| RESP-10 | Use 200% zoom and a narrow viewport. | No horizontal overflow or clipped controls appear. |
| RESP-11 | Inspect dark-theme errors and modals. | Contrast is sufficient. |

## 17. Dedicated read-only folder suite

### 17.1 Setup

1. As the owner, create `webqa_readonly` containing `a.txt` and `sub/b.txt`.
2. Share the folder with the recipient using permissions `1` (read only).
3. Ensure the recipient has no other share covering the same path.
4. Confirm that the recipient can list and download the folder but cannot modify it.

For this suite, read-only means no content or metadata mutation through the recipient's DAV session. In particular, `PROPPATCH favorite` is expected to be rejected under the current server policy unless the product explicitly defines favorites as per-user metadata.

### 17.2 Read-only WebDAV and UI scenarios

| ID | Steps | Expected result |
|---|---|---|
| RO-01 | As recipient, PROPFIND the shared folder and its children. | 207 responses contain the expected entries. |
| RO-02 | As recipient, GET a shared file. | 200 response and content match the original file. |
| RO-03 | As recipient, send HEAD to a shared file. | 200 response with correct metadata. |
| RO-04 | Download one file and the whole folder as ZIP. | Both downloads succeed without changing the source. |
| RO-05 | Request a preview for an authorized shared image. | Preview is returned only for the authorized user/path. |
| RO-06 | PUT to an existing shared file. | 403; content and versions remain unchanged. |
| RO-07 | PUT a new file into the read-only folder. | 403; no file is created. |
| RO-08 | Send MKCOL inside the read-only folder. | 403; no folder is created. |
| RO-09 | DELETE a file and then the folder. | 403; both remain present. |
| RO-10 | MOVE a file out of the read-only folder. | 403 because source delete permission is missing. |
| RO-11 | MOVE a file into the read-only folder. | 403 because destination create permission is missing. |
| RO-12 | COPY a readable file from the read-only folder to a writable destination. | Under Nextcloud semantics, COPY requires read on the source and create on the destination; it succeeds and the source remains unchanged. |
| RO-13 | COPY a file into the read-only folder. | 403; no destination file is created. |
| RO-14 | Send PROPPATCH favorite as the read-only recipient. | 403 under the current policy; no metadata change occurs. |
| RO-15 | Send LOCK for a new or existing read-only target. | Request is rejected and no empty file or lock state is created. |
| RO-16 | Send UNLOCK without authorization. | No unauthorized lock/state change occurs. |
| RO-17 | Start a chunked upload and finish with MOVE into the read-only folder. | The final operation is rejected and no temporary upload artifact remains. |
| RO-18 | Use browser upload and drag-and-drop in the read-only folder. | The server error is shown and no optimistic file appears. |
| RO-19 | Attempt rename, delete, and favorite from the recipient UI. | Actions fail cleanly and the UI rolls back or remains unchanged. |
| RO-20 | Use recipient list, search, preview, and download functions. | Read operations continue to work. |
| RO-21 | Attempt to create another share from the read-only recipient without the share bit. | 403 and no new share is created. |
| RO-22 | Perform the same write operations as the owner. | Owner operations succeed, proving the test folder is not globally read-only. |
| RO-23 | Add an edit share for one file inside the read-only folder. | That file becomes editable; other files remain read-only. |
| RO-24 | Add an edit share for a nested folder. | Edit permission applies only inside the nested folder; the parent remains read-only. |
| RO-25 | Add another read-only share covering the same path. | Effective permissions remain read-only; permissions are not accidentally reduced or duplicated. |
| RO-26 | Expire the read-only share. | Recipient listing and file access stop working. |
| RO-27 | Delete the share as owner. | The recipient mount disappears and subsequent access is denied. |
| RO-28 | Rename the shared folder as owner. | The recipient sees the updated mount without stale paths or duplicate entries. |
| RO-29 | Attempt to list/restore owner Trash and Versions as recipient. | Owner Trash/Versions are not exposed. |
| RO-30 | Restore/delete versions as owner while recipient has read-only access. | Owner operations work and do not grant recipient write access. |
| RO-31 | Open a read-only public link and attempt PUT, DELETE, MKCOL, MOVE, and LOCK. | Reads work and every mutation is rejected without filesystem changes. |
| RO-32 | Enable Hide download on a read-only public link. | UI and endpoints enforce the selected download policy consistently. |
| RO-33 | Run one read-only recipient and one edit recipient concurrently. | No partial writes, lost updates, or false success occur. |
| RO-34 | Inspect quota properties returned to the recipient. | The owner's private quota is not disclosed. |
| RO-35 | Open a read-only file from search results. | It opens for reading; edit actions remain denied. |
| RO-36 | Repeat the read-only tests with spaces, Unicode, `#`, and `%` in names. | Encoding, authorization, and filesystem behavior remain correct. |

## 18. Security and API contract scenarios

These are separate security tests and should run only in an isolated test environment.

| ID | Steps | Expected result |
|---|---|---|
| SEC-01 | Request another user's preview `fileId` while authenticated as a different user. | 404/403; no file content is returned. |
| SEC-02 | Create a share with `path=/../../...`. | Request is rejected and no share is created. |
| SEC-03 | Restore a Trash item with a traversal Destination. | Request is rejected and no file is written outside the user root. |
| SEC-04 | Share a file with HTML/script in its name. | Public HTML escapes the name. |
| SEC-05 | Create many links in the same second. | Tokens are unique and not predictable from timestamps. |
| SEC-06 | Test Hide download through direct file and public WebDAV requests. | The server enforces the policy, not only the button. |
| SEC-07 | Attempt LOCK on a read-only share. | No file creation or permission bypass occurs. |
| SEC-08 | Return an OCS error with HTTP 400/404. | OCS metadata status code matches the HTTP error. |
| SEC-09 | Create a share through a proxied HTTPS request. | Returned URL uses the correct Host and scheme. |
| SEC-10 | Inspect `item_source`/`file_source` in share JSON. | Values represent file IDs, not share row IDs. |
| SEC-11 | Request Recent with hidden paths and a large limit. | Hidden directories are skipped and the maximum limit is enforced. |
| SEC-12 | Inspect request logs during login and share creation. | Passwords and other secrets are not logged. |

## 19. Known observations to convert into regression tests

The following observations from the initial browser review should become explicit regression tests:

- a wrong password must not leave the login button in `Signing in...` indefinitely;
- the mobile Inspector backdrop must not block the main UI on initial load;
- Escape must close Details even when focus is outside the dialog;
- `/favicon.svg` must not produce an unexplained 404;
- tag labels must not display a duplicated `#`;
- single-file download must work in a fresh authenticated browser session;
- the existing ten-scenario Playwright suite is only a smoke suite and is not sufficient for release verification.
