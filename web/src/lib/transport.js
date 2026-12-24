import {
  listFiles,
  createFolder,
  renameItem,
  deleteItem,
  moveItem,
  uploadFile,
  fileUrl as buildAuthFileUrl,
} from './api.js';

/**
 * Unified transport adapter routing file operations to either authenticated WebDAV
 * or token-scoped public share endpoints (/s/{token}/api/...).
 */
export function createTransport({ user, auth, publicShareToken }) {
  const tokenEnc = publicShareToken ? encodeURIComponent(publicShareToken) : '';

  return {
    isPublic: Boolean(publicShareToken),

    async listDir(path = '') {
      if (publicShareToken) {
        const cleanPath = (path || '').replace(/^\/+|\/+$/g, '');
        const q = cleanPath ? `?path=${encodeURIComponent(cleanPath)}` : '';
        const res = await fetch(`/s/${tokenEnc}/api/list${q}`);
        if (!res.ok) throw new Error(`Failed to list folder (${res.status})`);
        const data = await res.json();
        return {
          items: (data.items || []).map((it) => ({
            ...it,
            lastModified: it.lastModified ? new Date(it.lastModified) : null,
          })),
        };
      }
      return listFiles(user, auth, path);
    },

    async mkdir(path, name) {
      if (publicShareToken) {
        const res = await fetch(`/s/${tokenEnc}/api/mkdir`, {
          method: 'POST',
          headers: { 'Content-Type': 'application/json' },
          body: JSON.stringify({ path, name }),
        });
        if (!res.ok) throw new Error((await res.text().catch(() => '')) || 'Failed to create folder');
        return;
      }
      const target = path ? `${path}/${name}` : name;
      await createFolder(user, auth, target);
    },

    async rename(item, newName) {
      if (publicShareToken) {
        const res = await fetch(`/s/${tokenEnc}/api/rename`, {
          method: 'POST',
          headers: { 'Content-Type': 'application/json' },
          body: JSON.stringify({ path: item.path, newName }),
        });
        if (!res.ok) throw new Error((await res.text().catch(() => '')) || 'Failed to rename');
        return;
      }
      const parent = item.path.includes('/') ? item.path.slice(0, item.path.lastIndexOf('/')) : '';
      const toPath = parent ? `${parent}/${newName}` : newName;
      await renameItem(user, auth, item.path, toPath);
    },

    async remove(paths) {
      if (publicShareToken) {
        const res = await fetch(`/s/${tokenEnc}/api/delete`, {
          method: 'POST',
          headers: { 'Content-Type': 'application/json' },
          body: JSON.stringify({ paths }),
        });
        if (!res.ok) throw new Error((await res.text().catch(() => '')) || 'Failed to delete');
        return;
      }
      for (const p of paths) {
        await deleteItem(user, auth, p);
      }
    },

    async move(sources, destDir) {
      if (publicShareToken) {
        const res = await fetch(`/s/${tokenEnc}/api/move`, {
          method: 'POST',
          headers: { 'Content-Type': 'application/json' },
          body: JSON.stringify({ sources, destDir }),
        });
        if (!res.ok) throw new Error((await res.text().catch(() => '')) || 'Failed to move');
        return;
      }
      for (const src of sources) {
        const name = src.split('/').pop();
        const dst = destDir ? `${destDir}/${name}` : name;
        await moveItem(user, auth, src, dst);
      }
    },

    async upload(targetPath, file, onProgress) {
      if (publicShareToken) {
        const res = await fetch(`/s/${tokenEnc}/api/upload?path=${encodeURIComponent(targetPath)}`, {
          method: 'POST',
          body: file,
        });
        if (!res.ok) throw new Error((await res.text().catch(() => '')) || 'Upload failed');
        onProgress?.(100);
        return;
      }
      await uploadFile(user, auth, targetPath, file, onProgress);
    },

    fileUrl(item) {
      if (publicShareToken) {
        const p = item?.path ?? '';
        return p ? `/s/${tokenEnc}/download?path=${encodeURIComponent(p)}` : `/s/${tokenEnc}/download`;
      }
      return buildAuthFileUrl(user, auth, item.path);
    },

    previewUrl(item) {
      if (publicShareToken) {
        const p = item?.path ?? '';
        return p ? `/s/${tokenEnc}/preview?path=${encodeURIComponent(p)}` : `/s/${tokenEnc}/preview`;
      }
      return '';
    },
  };
}
