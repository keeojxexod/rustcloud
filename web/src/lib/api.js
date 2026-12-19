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

export async function listFiles(user, auth, path = '') {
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
  return parsePropfind(xml, user, cleanPath);
}

function parsePropfind(xmlText, user, currentPath) {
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
      continue; // skip self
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

export async function createFolder(user, auth, folderPath) {
  const clean = folderPath.replace(/^\/+|\/+$/g, '').split('/').map(encodeURIComponent).join('/');
  const res = await fetch(`/remote.php/dav/files/${encodeURIComponent(user)}/${clean}/`, {
    method: 'MKCOL',
    headers: { Authorization: auth },
  });
  if (!res.ok && res.status !== 201) throw new Error(`MKCOL failed: ${res.status}`);
}

export function uploadFile(user, auth, targetPath, file, onProgress) {
  const clean = targetPath.replace(/^\/+|\/+$/g, '').split('/').map(encodeURIComponent).join('/');
  const url = `/remote.php/dav/files/${encodeURIComponent(user)}/${clean}`;
  return new Promise((resolve, reject) => {
    const xhr = new XMLHttpRequest();
    xhr.open('PUT', url, true);
    xhr.setRequestHeader('Authorization', auth);
    xhr.setRequestHeader('Content-Type', file.type || 'application/octet-stream');
    xhr.upload.onprogress = (e) => {
      if (e.lengthComputable && onProgress) {
        onProgress(Math.round((e.loaded / e.total) * 100));
      }
    };
    xhr.onload = () => {
      if (xhr.status >= 200 && xhr.status < 300) resolve();
      else reject(new Error(`Upload failed: ${xhr.status}`));
    };
    xhr.onerror = () => reject(new Error('Network error during upload'));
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

export async function searchFiles(auth, term) {
  const res = await fetch(`/ocs/v2.php/search/providers/files/search?term=${encodeURIComponent(term)}&format=json`, {
    headers: { Authorization: auth, 'OCS-APIRequest': 'true' },
  });
  if (!res.ok) return [];
  const data = await res.json();
  return data?.ocs?.data?.entries || [];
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
  if (!res.ok) return [];
  const data = await res.json();
  return (data || []).map((e) => ({
    name: e.name,
    path: e.path,
    isDir: !!e.isDir,
    size: e.size || 0,
    lastModified: e.lastModified ? new Date(e.lastModified * 1000) : null,
    contentType: '',
    fileId: '',
    favorite: false,
  }));
}

export async function downloadZip(auth, paths) {
  const res = await fetch('/api/download/zip', {
    method: 'POST',
    headers: {
      Authorization: auth,
      'Content-Type': 'application/json',
    },
    body: JSON.stringify({ paths }),
  });
  if (!res.ok) throw new Error(`ZIP download failed: ${res.status}`);
  const blob = await res.blob();
  const url = URL.createObjectURL(blob);
  const a = document.createElement('a');
  a.href = url;
  a.download = 'rustcloud-download.zip';
  document.body.appendChild(a);
  a.click();
  a.remove();
  setTimeout(() => URL.revokeObjectURL(url), 5000);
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
  if (!bytes || bytes < 1024) return { num: '0', unit: 'KB' };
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

export async function fetchActivity(auth, objectId = '') {
  const q = objectId ? `&object_id=${encodeURIComponent(objectId)}` : '';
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
  if (!res.ok && res.status !== 207) return [];
  const xmlText = await res.text();
  const doc = new DOMParser().parseFromString(xmlText, 'application/xml');
  const responses = Array.from(doc.getElementsByTagNameNS('DAV:', 'response'));
  const items = [];
  for (const resp of responses) {
    const href = resp.getElementsByTagNameNS('DAV:', 'href')[0]?.textContent || '';
    if (href.endsWith('/trash/') || href.endsWith('/trash')) continue;
    const prop = resp.getElementsByTagNameNS('DAV:', 'prop')[0];
    if (!prop) continue;
    const isDir = prop.getElementsByTagNameNS('DAV:', 'collection').length > 0;
    const name =
      prop.getElementsByTagNameNS('http://nextcloud.org/ns', 'trashbin-filename')[0]?.textContent ||
      prop.getElementsByTagNameNS('DAV:', 'displayname')[0]?.textContent ||
      decodeURIComponent(href.split('/').filter(Boolean).pop() || '');
    const orig =
      prop.getElementsByTagNameNS('http://nextcloud.org/ns', 'trashbin-original-location')[0]?.textContent || '';
    const size = parseInt(prop.getElementsByTagNameNS('DAV:', 'getcontentlength')[0]?.textContent || '0', 10) || 0;
    const delTime = parseInt(prop.getElementsByTagNameNS('http://nextcloud.org/ns', 'trashbin-deletion-time')[0]?.textContent || '0', 10) || 0;
    items.push({
      name,
      href,
      originalLocation: orig,
      isDir,
      size,
      deletedAt: delTime ? new Date(delTime * 1000) : null,
    });
  }
  return items;
}
