// WebDAV + OCS API client for Rustcloud

export function makeAuthHeader(user, pass) {
  return 'Basic ' + btoa(unescape(encodeURIComponent(`${user}:${pass}`)));
}

export async function verifyLogin(user, pass) {
  const auth = makeAuthHeader(user, pass);
  const res = await fetch(`/remote.php/dav/files/${encodeURIComponent(user)}/`, {
    method: 'PROPFIND',
    headers: {
      Authorization: auth,
      Depth: '0',
    },
  });
  if (!res.ok && res.status !== 207) {
    throw new Error(res.status === 401 ? 'Invalid username or password' : `Server error: ${res.status}`);
  }
  return auth;
}

export async function listFiles(user, auth, path = '', options = {}) {
  const cleanPath = path.replace(/^\/+|\/+$/g, '');
  const url = `/remote.php/dav/files/${encodeURIComponent(user)}/${cleanPath ? cleanPath.split('/').map(encodeURIComponent).join('/') + '/' : ''}`;
  const res = await fetch(url, {
    method: 'PROPFIND',
    headers: {
      Authorization: auth,
      Depth: '1',
      'Content-Type': 'application/xml',
    },
    body: `<?xml version="1.0"?>
<d:propfind xmlns:d="DAV:" xmlns:oc="http://owncloud.org/ns" xmlns:nc="http://nextcloud.org/ns">
  <d:prop>
    <d:displayname/>
    <d:getcontentlength/>
    <d:getlastmodified/>
    <d:getcontenttype/>
    <d:resourcetype/>
    <d:quota-used-bytes/>
    <d:quota-available-bytes/>
    <oc:fileid/>
    <oc:favorite/>
    <oc:size/>
  </d:prop>
</d:propfind>`,
  });
  if (!res.ok && res.status !== 207) {
    throw new Error(`PROPFIND failed: ${res.status}`);
  }
  const xml = await res.text();
  return parsePropfind(xml, user, cleanPath, options.includeSelf === true);
}

function parsePropfind(xmlText, user, currentPath, includeSelf = false) {
  const doc = new DOMParser().parseFromString(xmlText, 'application/xml');
  const responses = Array.from(doc.getElementsByTagNameNS('DAV:', 'response'));
  const prefix = `/remote.php/dav/files/${encodeURIComponent(user)}/`;
  const items = [];
  let quotaUsed = 0;
  let quotaAvailable = 0;

  for (const resp of responses) {
    const hrefEl = resp.getElementsByTagNameNS('DAV:', 'href')[0];
    const href = hrefEl ? hrefEl.textContent : '';
    let relPath = href;
    const idx = href.indexOf('/remote.php/dav/files/');
    if (idx !== -1) {
      const after = href.slice(idx + '/remote.php/dav/files/'.length);
      const slashIdx = after.indexOf('/');
      relPath = slashIdx !== -1 ? after.slice(slashIdx + 1) : '';
    }
    relPath = decodeURIComponent(relPath).replace(/^\/+|\/+$/g, '');
    const prop = resp.getElementsByTagNameNS('DAV:', 'prop')[0];
    if (!prop) continue;

    if (relPath === currentPath) {
      const qu = parseInt(prop.getElementsByTagNameNS('DAV:', 'quota-used-bytes')[0]?.textContent || '0', 10);
      const qa = parseInt(prop.getElementsByTagNameNS('DAV:', 'quota-available-bytes')[0]?.textContent || '0', 10);
      if (qu > 0) quotaUsed = qu;
      if (qa > 0) quotaAvailable = qa;
      if (!includeSelf) continue; // skip self
    }

    const isDir = prop.getElementsByTagNameNS('DAV:', 'collection').length > 0;
    const displayName = prop.getElementsByTagNameNS('DAV:', 'displayname')[0]?.textContent || relPath.split('/').pop() || '';
    const sizeStr = prop.getElementsByTagNameNS('DAV:', 'getcontentlength')[0]?.textContent
      || prop.getElementsByTagNameNS('http://owncloud.org/ns', 'size')[0]?.textContent
      || '0';
    const lastMod = prop.getElementsByTagNameNS('DAV:', 'getlastmodified')[0]?.textContent || '';
    const contentType = prop.getElementsByTagNameNS('DAV:', 'getcontenttype')[0]?.textContent || '';
    const fileId = prop.getElementsByTagNameNS('http://owncloud.org/ns', 'fileid')[0]?.textContent || '';
    const favorite = prop.getElementsByTagNameNS('http://owncloud.org/ns', 'favorite')[0]?.textContent === '1';

    items.push({
      name: displayName,
      path: relPath,
      isDir,
      size: parseInt(sizeStr, 10) || 0,
      lastModified: lastMod ? new Date(lastMod) : null,
      contentType,
      fileId,
      favorite,
    });
  }

  items.sort((a, b) => {
    if (a.isDir !== b.isDir) return a.isDir ? -1 : 1;
    return a.name.localeCompare(b.name, undefined, { sensitivity: 'base' });
  });
  return { items, quotaUsed, quotaAvailable };
}

export async function listFavorites(user, auth) {
  const cleanUser = encodeURIComponent(user);
  const res = await fetch(`/remote.php/dav/files/${cleanUser}/`, {
    method: 'SEARCH',
    headers: {
      Authorization: auth,
      'Content-Type': 'application/xml',
    },
    body: `<?xml version="1.0"?>
<d:searchrequest xmlns:d="DAV:" xmlns:oc="http://owncloud.org/ns">
  <d:basicsearch>
    <d:select><d:prop><oc:favorite/></d:prop></d:select>
    <d:from><d:scope><d:href>/remote.php/dav/files/${cleanUser}/</d:href></d:scope></d:from>
    <d:where><d:eq><d:prop><oc:favorite/></d:prop><d:literal>1</d:literal></d:eq></d:where>
  </d:basicsearch>
</d:searchrequest>`,
  });
  if (!res.ok && res.status !== 207) {
    throw new Error(`Favorites search failed: ${res.status}`);
  }
  const xml = await res.text();
  return parsePropfind(xml, user, '', false).items;
}

export async function createFolder(user, auth, folderPath) {
  const clean = folderPath.replace(/^\/+|\/+$/g, '').split('/').map(encodeURIComponent).join('/');
  const res = await fetch(`/remote.php/dav/files/${encodeURIComponent(user)}/${clean}/`, {
    method: 'MKCOL',
    headers: { Authorization: auth },
  });
  if (!res.ok && res.status !== 201) throw new Error(`MKCOL failed: ${res.status}`);
}

export function uploadFile(user, auth, targetPath, file, onProgress, signal) {
  const clean = targetPath.replace(/^\/+|\/+$/g, '').split('/').map(encodeURIComponent).join('/');
  const url = `/remote.php/dav/files/${encodeURIComponent(user)}/${clean}`;
  return new Promise((resolve, reject) => {
    if (signal?.aborted) {
      reject(new DOMException('Upload cancelled', 'AbortError'));
      return;
    }
    const xhr = new XMLHttpRequest();
    const onAbort = () => xhr.abort();
    signal?.addEventListener('abort', onAbort, { once: true });
    xhr.open('PUT', url, true);
    xhr.setRequestHeader('Authorization', auth);
    xhr.setRequestHeader('Content-Type', file.type || 'application/octet-stream');
    xhr.upload.onprogress = (e) => {
      if (e.lengthComputable && onProgress) {
        onProgress(Math.round((e.loaded / e.total) * 100), e.loaded, e.total);
      }
    };
    xhr.onload = () => {
      signal?.removeEventListener('abort', onAbort);
      if (xhr.status >= 200 && xhr.status < 300) resolve();
      else reject(new Error(`Upload failed: ${xhr.status}`));
    };
    xhr.onerror = () => {
      signal?.removeEventListener('abort', onAbort);
      reject(new Error('Network error during upload'));
    };
    xhr.onabort = () => {
      signal?.removeEventListener('abort', onAbort);
      reject(new DOMException('Upload cancelled', 'AbortError'));
    };
    xhr.send(file);
  });
}

export async function deleteItem(user, auth, itemPath) {
  const clean = itemPath.replace(/^\/+|\/+$/g, '').split('/').map(encodeURIComponent).join('/');
  const res = await fetch(`/remote.php/dav/files/${encodeURIComponent(user)}/${clean}`, {
    method: 'DELETE',
    headers: { Authorization: auth },
  });
  if (!res.ok && res.status !== 204) throw new Error(`Delete failed: ${res.status}`);
}

export async function moveItem(user, auth, fromPath, toPath) {
  const cleanFrom = fromPath.replace(/^\/+|\/+$/g, '').split('/').map(encodeURIComponent).join('/');
  const cleanTo = toPath.replace(/^\/+|\/+$/g, '').split('/').map(encodeURIComponent).join('/');
  const dest = `${window.location.origin}/remote.php/dav/files/${encodeURIComponent(user)}/${cleanTo}`;
  const res = await fetch(`/remote.php/dav/files/${encodeURIComponent(user)}/${cleanFrom}`, {
    method: 'MOVE',
    headers: {
      Authorization: auth,
      Destination: dest,
      Overwrite: 'F',
    },
  });
  if (!res.ok && res.status !== 201 && res.status !== 204) {
    throw new Error(`Move failed: ${res.status}`);
  }
}

function normalizedMovePath(path) {
  return path.replace(/^\/+|\/+$/g, '').replace(/\\/g, '/');
}

function movePathContains(parent, child) {
  const normalizedParent = normalizedMovePath(parent);
  const normalizedChild = normalizedMovePath(child);
  return normalizedParent === ''
    || normalizedChild === normalizedParent
    || normalizedChild.startsWith(`${normalizedParent}/`);
}

export async function moveItems(user, auth, moves, concurrency = 8) {
  const results = new Array(moves.length).fill(false);
  const groups = new Map();
  moves.forEach((move, index) => {
    // Overwrite:F is a check-then-act operation on the server. Keep moves
    // targeting the same name ordered instead of racing to overwrite it.
    const key = normalizedMovePath(move.toPath).toLowerCase();
    if (!groups.has(key)) groups.set(key, []);
    groups.get(key).push(index);
  });
  const hasOverlappingPaths = moves.some((move, index) => moves.some((other, otherIndex) =>
    index !== otherIndex && (
      movePathContains(move.fromPath, other.toPath)
      || movePathContains(other.fromPath, move.toPath)
    )
  ));
  const groupsToRun = hasOverlappingPaths
    ? [moves.map((_, index) => index)]
    : [...groups.values()];
  let nextGroup = 0;
  const worker = async () => {
    while (nextGroup < groupsToRun.length) {
      const group = groupsToRun[nextGroup++];
      for (const index of group) {
        const { fromPath, toPath } = moves[index];
        try {
          await moveItem(user, auth, fromPath, toPath);
          results[index] = true;
        } catch {
          results[index] = false;
        }
      }
    }
  };
  const workerCount = Math.min(Math.max(1, concurrency), groupsToRun.length);
  await Promise.all(Array.from({ length: workerCount }, () => worker()));
  return results;
}

export async function toggleFavorite(user, auth, itemPath, fav) {
  const clean = itemPath.replace(/^\/+|\/+$/g, '').split('/').map(encodeURIComponent).join('/');
  const res = await fetch(`/remote.php/dav/files/${encodeURIComponent(user)}/${clean}`, {
    method: 'PROPPATCH',
    headers: {
      Authorization: auth,
      'Content-Type': 'application/xml',
    },
    body: `<?xml version="1.0"?>
<d:propertyupdate xmlns:d="DAV:" xmlns:oc="http://owncloud.org/ns">
  <d:set><d:prop><oc:favorite>${fav ? 1 : 0}</oc:favorite></d:prop></d:set>
</d:propertyupdate>`,
  });
  if (!res.ok && res.status !== 207) throw new Error(`PROPPATCH failed: ${res.status}`);
}

export async function searchFiles(auth, term, limit = 30, cursor = 0) {
  const res = await fetch(
    `/ocs/v2.php/search/providers/files/search?term=${encodeURIComponent(term)}&limit=${limit}&cursor=${cursor}&format=json`,
    { headers: { Authorization: auth, 'OCS-APIRequest': 'true' } }
  );
  if (!res.ok) return [];
  const data = await res.json();
  return data?.ocs?.data?.entries || [];
}

export async function searchFilesPage(auth, term, { limit = 100, cursor = 0, sort = 'name', direction = 'asc', type = '', mime = '' } = {}) {
  const params = new URLSearchParams({
    term,
    limit: String(limit),
    cursor: String(cursor),
    sort,
    direction,
    format: 'json',
  });
  if (type) params.set('type', type);
  if (mime) params.set('mime', mime);
  const res = await fetch(
    `/ocs/v2.php/search/providers/files/search?${params}`,
    { headers: { Authorization: auth, 'OCS-APIRequest': 'true' } }
  );
  if (!res.ok) throw new Error(`Search failed: ${res.status}`);
  const data = await res.json();
  const payload = data?.ocs?.data || {};
  return {
    entries: payload.entries || [],
    isPaginated: Boolean(payload.isPaginated),
    cursor: payload.cursor ?? null,
    total: typeof payload.total === 'number' ? payload.total : null,
    fileTotal: typeof payload.fileTotal === 'number' ? payload.fileTotal : null,
  };
}

export async function searchFilesAll(auth, term) {
  const all = [];
  let cursor = 0;
  for (let page = 0; page < 50; page++) {
    const res = await fetch(
      `/ocs/v2.php/search/providers/files/search?term=${encodeURIComponent(term)}&limit=100&cursor=${cursor}&format=json`,
      { headers: { Authorization: auth, 'OCS-APIRequest': 'true' } }
    );
    if (!res.ok) break;
    const data = await res.json();
    const payload = data?.ocs?.data;
    const entries = payload?.entries || [];
    all.push(...entries);
    if (!payload?.isPaginated || payload?.cursor == null || entries.length === 0) break;
    cursor = payload.cursor;
  }
  return all;
}

export async function listShares(auth, path = '') {
  const q = path ? `path=${encodeURIComponent('/' + path.replace(/^\/+/, ''))}&` : '';
  const res = await fetch(`/ocs/v2.php/apps/files_sharing/api/v1/shares?${q}format=json`, {
    headers: { Authorization: auth, 'OCS-APIRequest': 'true' },
  });
  if (!res.ok) return [];
  const data = await res.json();
  return data?.ocs?.data || [];
}

export async function listSharedWithMe(auth) {
  const res = await fetch(`/ocs/v2.php/apps/files_sharing/api/v1/shares?shared_with_me=true&format=json`, {
    headers: { Authorization: auth, 'OCS-APIRequest': 'true' },
  });
  if (!res.ok) return [];
  const data = await res.json();
  return data?.ocs?.data || [];
}

export async function fetchRecentFiles(auth, limit = 50) {
  const res = await fetch(`/api/recent?limit=${limit}`, {
    headers: { Authorization: auth },
  });
  if (!res.ok) throw new Error(`Failed to load recent files (HTTP ${res.status})`);
  const data = await res.json();
  if (!Array.isArray(data)) throw new Error('Invalid recent files response');
  return data.map((e) => ({
    name: e.name,
    path: e.path,
    isDir: !!e.isDir,
    size: e.size || 0,
    lastModified: e.lastModified ? new Date(e.lastModified * 1000) : null,
    contentType: e.contentType || '',
    fileId: '',
    favorite: false,
  }));
}

export async function downloadZip(auth, paths) {
  const res = await fetch('/api/download/zip/ticket', {
    method: 'POST',
    headers: {
      Authorization: auth,
      'Content-Type': 'application/json',
    },
    body: JSON.stringify({ paths }),
  });
  if (!res.ok) throw new Error(`ZIP download failed: ${res.status}`);
  const { ticket } = await res.json();
  const a = document.createElement('a');
  a.href = `/api/download/zip?ticket=${encodeURIComponent(ticket)}`;
  a.download = 'rustcloud-download.zip';
  document.body.appendChild(a);
  a.click();
  a.remove();
}

export async function fetchServerTags(auth) {
  const res = await fetch('/api/tags', { headers: { Authorization: auth } });
  if (!res.ok) return {};
  return (await res.json()) || {};
}

export async function addServerTag(auth, path, tag) {
  await fetch('/api/tags', {
    method: 'POST',
    headers: { Authorization: auth, 'Content-Type': 'application/json' },
    body: JSON.stringify({ path, tag }),
  });
}

export async function removeServerTag(auth, path, tag) {
  await fetch('/api/tags', {
    method: 'DELETE',
    headers: { Authorization: auth, 'Content-Type': 'application/json' },
    body: JSON.stringify({ path, tag }),
  });
}

export async function searchSharees(auth, search = '') {
  const res = await fetch(
    `/ocs/v2.php/apps/files_sharing/api/v1/sharees?format=json&itemType=file&search=${encodeURIComponent(search)}`,
    { headers: { Authorization: auth, 'OCS-APIRequest': 'true' } }
  );
  if (!res.ok) return [];
  const data = await res.json();
  const exact = data?.ocs?.data?.exact?.users || [];
  const users = data?.ocs?.data?.users || [];
  return [...exact, ...users].map((u) => ({
    id: u?.value?.shareWith || u?.label || '',
    label: u?.label || u?.value?.shareWith || '',
  })).filter((u) => u.id);
}

export async function createPublicShare(auth, path, options = {}) {
  const form = new URLSearchParams();
  form.set('path', '/' + path.replace(/^\/+/, ''));
  form.set('shareType', String(options.shareType ?? 3));
  if (options.shareWith) form.set('shareWith', options.shareWith);
  if (options.permissions != null) form.set('permissions', String(options.permissions));
  if (options.password) form.set('password', options.password);
  if (options.expireDate) form.set('expireDate', options.expireDate);
  if (options.note) form.set('note', options.note);
  if (options.hideDownload) form.set('hideDownload', '1');
  const res = await fetch(`/ocs/v2.php/apps/files_sharing/api/v1/shares?format=json`, {
    method: 'POST',
    headers: {
      Authorization: auth,
      'OCS-APIRequest': 'true',
      'Content-Type': 'application/x-www-form-urlencoded',
    },
    body: form.toString(),
  });
  if (!res.ok) throw new Error(`Share failed: ${res.status}`);
  const data = await res.json();
  return data?.ocs?.data;
}

export async function deleteShare(auth, shareId) {
  const res = await fetch(`/ocs/v2.php/apps/files_sharing/api/v1/shares/${shareId}?format=json`, {
    method: 'DELETE',
    headers: { Authorization: auth, 'OCS-APIRequest': 'true' },
  });
  if (!res.ok) throw new Error(`Delete share failed: ${res.status}`);
}

export function formatBytes(bytes) {
  if (!bytes || bytes < 1024) return '0 KB';
  const kb = bytes / 1024;
  if (kb < 1000) return `${Math.round(kb)} KB`;
  const mb = kb / 1024;
  if (mb < 1000) return `${mb >= 100 ? mb.toFixed(0) : mb.toFixed(1)} MB`;
  const gb = mb / 1024;
  return `${gb >= 100 ? gb.toFixed(0) : gb.toFixed(1)} GB`;
}

export function formatSizeParts(bytes, isDir = false) {
  if (isDir && !bytes) return { num: '—', unit: '' };
  if (!bytes || bytes < 1024) return { num: '< 1', unit: 'KB' };
  const kb = bytes / 1024;
  if (kb < 1000) return { num: String(Math.round(kb)), unit: 'KB' };
  const mb = kb / 1024;
  if (mb < 1000) return { num: mb >= 100 ? mb.toFixed(0) : mb.toFixed(1), unit: 'MB' };
  const gb = mb / 1024;
  return { num: gb >= 100 ? gb.toFixed(0) : gb.toFixed(1), unit: 'GB' };
}

export function formatDate(date) {
  if (!date) return '—';
  const d = date instanceof Date ? date : new Date(date);
  if (isNaN(d.getTime())) return '—';
  const y = d.getFullYear();
  const m = String(d.getMonth() + 1).padStart(2, '0');
  const day = String(d.getDate()).padStart(2, '0');
  return `${y}-${m}-${day}`;
}

export function formatDateTime(date) {
  if (!date) return '—';
  const d = date instanceof Date ? date : new Date(date);
  if (isNaN(d.getTime())) return '—';
  const hours = String(d.getHours()).padStart(2, '0');
  const minutes = String(d.getMinutes()).padStart(2, '0');
  return `${formatDate(d)} ${hours}:${minutes}`;
}

export async function fetchActivity(auth, objectId = '', limit = 50) {
  const safeLimit = Math.max(1, Math.min(200, Number(limit) || 50));
  const q = `${objectId ? `&object_id=${encodeURIComponent(objectId)}` : ''}&limit=${safeLimit}`;
  try {
    const res = await fetch(`/ocs/v2.php/apps/activity/api/v2/activity?format=json${q}`, {
      headers: { Authorization: auth, 'OCS-APIRequest': 'true' },
    });
    if (!res.ok) return [];
    const data = await res.json();
    return data?.ocs?.data || [];
  } catch {
    return [];
  }
}

export async function fetchPreviewBlob(auth, url) {
  const res = await fetch(url, { headers: { Authorization: auth } });
  if (!res.ok) return null;
  const blob = await res.blob();
  return URL.createObjectURL(blob);
}

function encodeDavPath(path) {
  return path.split('/').map((part) => encodeURIComponent(part)).join('/');
}

function hasEncodedPathTraversal(value) {
  try {
    const decoded = decodeURIComponent(value);
    return decoded.includes('/') || decoded.includes('\\') || decoded === '.' || decoded === '..' ||
      decoded.split('/').some((part) => part === '.' || part === '..');
  } catch {
    // A literal percent sign is valid in a filename; encodeURIComponent will
    // escape it before the request is sent.
    return false;
  }
}

/** Trash entries are direct children of the collection, never paths. */
export function assertSafeTrashEntryName(entryName) {
  const name = String(entryName || '');
  if (
    !name || name === '.' || name === '..' ||
    name.includes('/') || name.includes('\\') || name.includes('\0') ||
    hasEncodedPathTraversal(name)
  ) {
    throw new Error('Invalid Trash entry name');
  }
  return name;
}

/** A restore destination is always a relative path below the user's DAV root. */
export function assertSafeUserPath(path) {
  const value = String(path || '');
  if (
    !value || value.startsWith('/') || value.includes('\\') ||
    value.includes(':') || value.includes('\0')
  ) {
    throw new Error('Invalid restore destination');
  }
  const parts = value.split('/');
  if (parts.some((part) => !part || part === '.' || part === '..' || hasEncodedPathTraversal(part)) || parts[0] === '.rustcloud') {
    throw new Error('Invalid restore destination');
  }
  return value;
}

/**
 * Convert the server's original-location metadata to a safe DAV-relative path.
 * Rustcloud currently stores a filesystem path there, while Nextcloud often
 * stores a DAV path. Both forms are accepted; Windows absolute paths without
 * a recognizable user root are rejected instead of being sent as Destination.
 */
export function originalLocationToPath(originalLocation, user) {
  let value = String(originalLocation || '').trim().replaceAll('\\', '/');
  if (!value) return null;

  const davMarker = `/remote.php/dav/files/${user}/`;
  const davIndex = value.indexOf(davMarker);
  if (davIndex >= 0) {
    value = value.slice(davIndex + davMarker.length);
  } else {
    // The Rustcloud metadata contains the user root. Use its last matching
    // path segment so similarly named parent directories do not confuse it.
    const userMarker = `/${user}/`;
    const userIndex = value.lastIndexOf(userMarker);
    if (userIndex >= 0) value = value.slice(userIndex + userMarker.length);
    else if (value.startsWith(`${user}/`)) value = value.slice(user.length + 1);
    else if (/^[A-Za-z]:\//.test(value)) return null;
    // A leading slash is the usual Nextcloud original-location form. It is
    // made relative here; `..`, backslashes and drive paths are still rejected.
    value = value.replace(/^\/+/, '');
  }

  value = value.replace(/^\/+/, '');
  try {
    return assertSafeUserPath(value);
  } catch {
    return null;
  }
}

export function trashEntryNameFromHref(href, user) {
  try {
    const url = new URL(href, 'http://localhost');
    const pathname = decodeURIComponent(url.pathname);
    const prefix = `/remote.php/dav/trashbin/${user}/trash/`;
    if (!pathname.startsWith(prefix)) return null;
    let entry = pathname.slice(prefix.length);
    // Some servers include a trailing slash on collection entries.
    if (entry.endsWith('/')) entry = entry.slice(0, -1);
    if (!entry || entry.includes('/')) return null;
    return assertSafeTrashEntryName(entry);
  } catch {
    return null;
  }
}

export function trashEntryUrl(user, entryName) {
  const name = assertSafeTrashEntryName(entryName);
  return `/remote.php/dav/trashbin/${encodeURIComponent(user)}/trash/${encodeURIComponent(name)}`;
}

export function trashRestoreDestination(user, item, origin = window.location.origin) {
  const entryName = assertSafeTrashEntryName(item?.trashEntry || item?.path);
  const originalPath = item?.originalPath || originalLocationToPath(item?.originalLocation, user);
  const safePath = assertSafeUserPath(originalPath);
  const destination = `${origin}/remote.php/dav/files/${encodeURIComponent(user)}/${encodeDavPath(safePath)}`;
  // Validate the constructed URL as well as the source metadata. This keeps
  // encoded separators and traversal segments from crossing the DAV root.
  const parsed = new URL(destination);
  const expectedPrefix = `/remote.php/dav/files/${encodeURIComponent(user)}/`;
  if (!parsed.pathname.startsWith(expectedPrefix)) throw new Error('Invalid restore destination');
  return { entryName, originalPath: safePath, destination: parsed.toString() };
}

export async function listTrash(user, auth) {
  const res = await fetch(`/remote.php/dav/trashbin/${encodeURIComponent(user)}/trash/`, {
    method: 'PROPFIND',
    headers: {
      Authorization: auth,
      Depth: '1',
      'Content-Type': 'application/xml',
    },
    body: `<?xml version="1.0"?>
<d:propfind xmlns:d="DAV:" xmlns:oc="http://owncloud.org/ns" xmlns:nc="http://nextcloud.org/ns">
  <d:prop>
    <d:displayname/>
    <d:getcontentlength/>
    <d:getlastmodified/>
    <d:resourcetype/>
    <nc:trashbin-filename/>
    <nc:trashbin-original-location/>
    <nc:trashbin-deletion-time/>
  </d:prop>
</d:propfind>`,
  });
  if (!res.ok && res.status !== 207) throw new Error(`Trash listing failed: ${res.status}`);
  const xmlText = await res.text();
  const doc = new DOMParser().parseFromString(xmlText, 'application/xml');
  const responses = Array.from(doc.getElementsByTagNameNS('DAV:', 'response'));
  const items = [];
  for (const resp of responses) {
    const href = resp.getElementsByTagNameNS('DAV:', 'href')[0]?.textContent || '';
    const entryName = trashEntryNameFromHref(href, user);
    // Skip the collection itself and any malformed/traversing entry.
    if (!entryName) continue;
    const prop = resp.getElementsByTagNameNS('DAV:', 'prop')[0];
    if (!prop) continue;
    const isDir = prop.getElementsByTagNameNS('DAV:', 'collection').length > 0;
    const name =
      prop.getElementsByTagNameNS('http://nextcloud.org/ns', 'trashbin-filename')[0]?.textContent ||
      prop.getElementsByTagNameNS('DAV:', 'displayname')[0]?.textContent ||
      entryName;
    const orig =
      prop.getElementsByTagNameNS('http://nextcloud.org/ns', 'trashbin-original-location')[0]?.textContent || '';
    const size = parseInt(prop.getElementsByTagNameNS('DAV:', 'getcontentlength')[0]?.textContent || '0', 10) || 0;
    const contentType =
      prop.getElementsByTagNameNS('DAV:', 'getcontenttype')[0]?.textContent ||
      (isDir ? 'httpd/unix-directory' : '');
    const delTime = parseInt(prop.getElementsByTagNameNS('http://nextcloud.org/ns', 'trashbin-deletion-time')[0]?.textContent || '0', 10) || 0;
    items.push({
      // `path` is the unique Trash entry key used by the existing selection
      // and list/grid components. It is never used as a files DAV path.
      name,
      path: entryName,
      trashEntry: entryName,
      href,
      originalPath: originalLocationToPath(orig, user),
      originalLocation: orig,
      isDir,
      size,
      deletedAt: delTime ? new Date(delTime * 1000) : null,
      lastModified: null,
      contentType,
      fileId: '',
      favorite: false,
    });
  }
  return items;
}

export async function restoreTrashItem(user, auth, item) {
  const { entryName, destination } = trashRestoreDestination(user, item);
  const res = await fetch(trashEntryUrl(user, entryName), {
    method: 'MOVE',
    headers: {
      Authorization: auth,
      Destination: destination,
      // Never silently overwrite a file that was created after deletion.
      Overwrite: 'F',
    },
  });
  if (res.status !== 201 && res.status !== 204) {
    throw new Error(res.status === 412
      ? `Cannot restore “${item.name}”: the destination already exists`
      : `Restore failed: ${res.status}`);
  }
}

export async function deleteTrashItem(user, auth, item) {
  const entryName = assertSafeTrashEntryName(item?.trashEntry || item?.path);
  const url = trashEntryUrl(user, entryName);
  const sendDelete = (target) => fetch(target, {
    method: 'DELETE',
    headers: { Authorization: auth },
  });
  let res = await sendDelete(url);
  // Some DAV servers expose collections only with a trailing slash. Retry
  // only for routing errors; a successful delete is never repeated.
  if (res.status === 404 || res.status === 405) res = await sendDelete(`${url}/`);
  if (res.status !== 204 && res.status !== 200) throw new Error(`Permanent delete failed: ${res.status}`);
}

export async function emptyTrash(user, auth) {
  const res = await fetch(`/remote.php/dav/trashbin/${encodeURIComponent(user)}/trash/`, {
    method: 'DELETE',
    headers: { Authorization: auth },
  });
  if (res.status !== 204 && res.status !== 200) throw new Error(`Empty Trash failed: ${res.status}`);
}

function fileVersionUrl(user, fileId, timestamp = null) {
  const base = `/remote.php/dav/versions/${encodeURIComponent(user)}/versions/${encodeURIComponent(fileId)}`;
  return timestamp == null ? `${base}/` : `${base}/${encodeURIComponent(timestamp)}`;
}

export async function listFileVersions(auth, user, fileId, currentMtime = null) {
  const res = await fetch(fileVersionUrl(user, fileId), {
    method: 'PROPFIND',
    headers: {
      Authorization: auth,
      Depth: '1',
      'Content-Type': 'application/xml',
    },
    body: `<?xml version="1.0"?>
<d:propfind xmlns:d="DAV:">
  <d:prop>
    <d:getlastmodified/>
    <d:getcontentlength/>
    <d:getcontenttype/>
    <d:getetag/>
    <d:resourcetype/>
    <oc:is-current/>
  </d:prop>
</d:propfind>`,
  });
  if (!res.ok && res.status !== 207) throw new Error(`Version list failed: ${res.status}`);
  const doc = new DOMParser().parseFromString(await res.text(), 'application/xml');
  const entries = [];
  for (const response of Array.from(doc.getElementsByTagNameNS('DAV:', 'response'))) {
    const prop = response.getElementsByTagNameNS('DAV:', 'prop')[0];
    if (!prop || prop.getElementsByTagNameNS('DAV:', 'collection').length > 0) continue;
    const href = response.getElementsByTagNameNS('DAV:', 'href')[0]?.textContent || '';
    const dateText = prop.getElementsByTagNameNS('DAV:', 'getlastmodified')[0]?.textContent || '';
    const date = dateText ? new Date(dateText) : null;
    const validDate = date && !isNaN(date.getTime()) ? date : null;
    const hrefTimestamp = Number(href.split('/').filter(Boolean).pop());
    const timestamp = Number.isFinite(hrefTimestamp) && hrefTimestamp > 0
      ? hrefTimestamp
      : validDate
        ? Math.floor(validDate.getTime() / 1000)
        : 0;
    entries.push({
      timestamp,
      date: validDate,
      size: parseInt(prop.getElementsByTagNameNS('DAV:', 'getcontentlength')[0]?.textContent || '0', 10) || 0,
      contentType: prop.getElementsByTagNameNS('DAV:', 'getcontenttype')[0]?.textContent || '',
      etag: prop.getElementsByTagNameNS('DAV:', 'getetag')[0]?.textContent || '',
      serverCurrent: prop.getElementsByTagNameNS('http://owncloud.org/ns', 'is-current')[0]?.textContent === '1',
      href,
    });
  }
  const currentTimestamp = currentMtime instanceof Date
    ? Math.floor(currentMtime.getTime() / 1000)
    : Number(currentMtime) || null;
  const flaggedCurrent = entries.findIndex((entry) => entry.serverCurrent);
  const foundCurrent = flaggedCurrent >= 0
    ? flaggedCurrent
    : currentTimestamp
      ? entries.findIndex((entry) => entry.timestamp === currentTimestamp)
      : -1;
  const currentIndex = foundCurrent >= 0 ? foundCurrent : 0;
  return entries
    .map((entry, index) => ({ ...entry, isCurrent: index === currentIndex }))
    .sort((a, b) => b.timestamp - a.timestamp);
}

export async function deleteFileVersion(auth, user, fileId, timestamp) {
  const res = await fetch(fileVersionUrl(user, fileId, timestamp), {
    method: 'DELETE',
    headers: { Authorization: auth },
  });
  if (res.status !== 204 && res.status !== 200) throw new Error(`Delete version failed: ${res.status}`);
}

export async function restoreFileVersion(auth, user, fileId, timestamp, filename) {
  const destination = `/remote.php/dav/versions/${encodeURIComponent(user)}/restore/${encodeURIComponent(filename)}`;
  const res = await fetch(fileVersionUrl(user, fileId, timestamp), {
    method: 'MOVE',
    headers: {
      Authorization: auth,
      Destination: destination,
    },
  });
  if (res.status !== 204 && res.status !== 200) throw new Error(`Restore version failed: ${res.status}`);
}

export async function downloadFileVersion(auth, user, fileId, timestamp, filename) {
  const res = await fetch(fileVersionUrl(user, fileId, timestamp), {
    headers: { Authorization: auth },
  });
  if (!res.ok) throw new Error(`Download version failed: ${res.status}`);
  const blob = await res.blob();
  const url = URL.createObjectURL(blob);
  const link = document.createElement('a');
  const dot = filename.lastIndexOf('.');
  link.href = url;
  link.download = dot > 0
    ? `${filename.slice(0, dot)}-${timestamp}${filename.slice(dot)}`
    : `${filename}-${timestamp}`;
  document.body.appendChild(link);
  link.click();
  link.remove();
  setTimeout(() => URL.revokeObjectURL(url), 1000);
}
