function toDate(value) {
  const date = value instanceof Date ? value : new Date(value);
  return Number.isNaN(date.getTime()) ? null : date;
}

function pad(value) {
  return String(value).padStart(2, '0');
}

/** Local calendar day used for Activity group headings. */
export function activityDay(value) {
  const date = toDate(value);
  if (!date) return 'Unknown date';
  return `${date.getFullYear()}-${pad(date.getMonth() + 1)}-${pad(date.getDate())}`;
}

/** Local time used for each Activity row. */
export function activityTime(value) {
  const date = toDate(value);
  if (!date) return '—';
  return `${pad(date.getHours())}:${pad(date.getMinutes())}`;
}

/**
 * Convert an Activity API record to a compact action description.
 * Filenames are only included when they carry information (renames).
 */
export function activityText(activity) {
  const subject = activity?.subject || activity?.message || '';
  const type = activity?.type || '';

  switch (type) {
    case 'file_created':
      return /copied/i.test(subject) ? 'copied file' : 'created file';
    case 'file_changed':
    case 'file_updated':
      return 'changed file';
    case 'file_deleted':
      return 'deleted file';
    case 'file_moved':
      return 'moved file';
    case 'file_renamed': {
      const match = subject.match(/\brenamed\s+(.+?)\s+to\s+(.+)$/i);
      return match ? `renamed ${match[1]} → ${match[2]}` : 'renamed file';
    }
    case 'file_restored':
    case 'file_restored_version':
    case 'version_restored':
      return 'restored earlier version';
    case 'file_shared':
      return 'shared file with you';
    case 'share_created':
      return 'created share';
    case 'share_removed':
      return 'removed share';
    case 'link_created':
      return 'created share link';
    case 'file_favorited':
      return 'added file to favorites';
    case 'file_unfavorited':
      return 'removed file from favorites';
    default: {
      const fallback = subject.replace(/^You\s+/i, '').trim();
      return fallback || 'file event';
    }
  }
}

/** Group records by local day while preserving their original order. */
export function groupActivityByDay(items) {
  const groups = [];
  const byDay = new Map();
  for (const item of items || []) {
    const day = activityDay(item?.datetime);
    if (!byDay.has(day)) {
      const group = { day, items: [] };
      byDay.set(day, group);
      groups.push(group);
    }
    byDay.get(day).items.push(item);
  }
  return groups;
}
