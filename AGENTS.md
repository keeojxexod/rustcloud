# Agent Rules

## Client-facing paths

- Always return paths to clients as paths relative to the authenticated user's DAV root.
- Never expose absolute filesystem paths, Windows drive letters, server data-directory names, or host-specific storage locations.
- Preserve the existing API convention for a leading `/`, but the path must identify a location inside the user's DAV namespace, not a location on the server filesystem.
- Apply this rule to WebDAV, OCS, activity, Trash, versions, sharing, search, and every other client-facing API.
- Reject path traversal and other unsafe paths instead of silently ignoring them or returning a successful response.

## Security and API input validation

- Validate every API input before using it: paths, file IDs, share tokens, pagination values, and JSON/form fields.
- Always verify that the requested file belongs to the authenticated user or is covered by an active share visible to that user.
- Never allow a path to escape the authenticated user's root or a share's root, including `..`, absolute paths, drive prefixes, encoded traversal, and symlink escapes.
- Prefer the SQLite index as the source of truth for existing files; do not treat an arbitrary server-disk path as authorized merely because it exists.
- Log denied or malformed file-access attempts on the server and return an error to the client without exposing the filesystem path.
- Apply the same checks to reads, writes, downloads, restores, shares, versions, Trash, and WebDAV methods.
