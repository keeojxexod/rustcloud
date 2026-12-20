export function sortItems(items, sortBy, sortDir, trash = false) {
  return [...items].sort((a, b) => {
    if (a.isDir !== b.isDir) return a.isDir ? -1 : 1;

    let cmp = 0;
    if (sortBy === 'name') {
      cmp = a.name.localeCompare(b.name, undefined, { sensitivity: 'base' });
    } else if (sortBy === 'size') {
      cmp = (Number(a.size) || 0) - (Number(b.size) || 0);
    } else if (sortBy === 'date') {
      const aDate = trash ? a.deletedAt : a.lastModified;
      const bDate = trash ? b.deletedAt : b.lastModified;
      cmp = (aDate?.getTime() || 0) - (bDate?.getTime() || 0);
    } else if (sortBy === 'originalPath' && trash) {
      cmp = (a.originalPath || '').localeCompare(b.originalPath || '', undefined, { sensitivity: 'base' });
    }
    return sortDir === 'asc' ? cmp : -cmp;
  });
}
