const GROUPS = {
  folders: {
    label: 'Folders',
    mime: ['httpd/unix-directory'],
  },
  images: {
    label: 'Images',
    mime: [
      'image/png', 'image/jpeg', 'image/gif', 'image/svg+xml',
      'image/vnd.microsoft.icon', 'image/webp', 'image/bmp', 'image/tiff',
      'image/avif', 'image/heic', 'image/heif',
    ],
  },
  audio: {
    label: 'Audio',
    mime: [
      'audio/mpeg', 'audio/wav', 'audio/ogg', 'audio/flac', 'audio/aac',
      'audio/mp4', 'audio/x-ms-wma', 'audio/aiff', 'audio/midi', 'audio/webm',
    ],
  },
  video: {
    label: 'Video',
    mime: [
      'video/mp4', 'video/webm', 'video/x-matroska', 'video/x-msvideo',
      'video/quicktime', 'video/mpeg', 'video/ogg', 'video/x-ms-wmv',
      'video/x-m4v', 'video/x-flv', 'video/mp2t',
    ],
  },
  archives: {
    label: 'Archives',
    mime: [
      'application/zip', 'application/x-rar', 'application/x-7z-compressed',
      'application/x-tar', 'application/gzip', 'application/x-bzip2',
      'application/x-xz', 'application/x-bzip', 'application/x-compress',
      'application/x-lzma', 'application/lz4', 'application/zstd',
      'application/vnd.ms-cab-compressed',
    ],
  },
  docs: {
    label: 'Documents',
    mime: [
      'application/pdf', 'text/plain', 'text/csv', 'application/msword',
      'application/vnd.openxmlformats-officedocument.wordprocessingml.document',
      'application/vnd.ms-word.document.macroEnabled.12',
      'application/vnd.openxmlformats-officedocument.wordprocessingml.template',
      'application/vnd.ms-word.template.macroEnabled.12',
      'application/vnd.ms-excel',
      'application/vnd.openxmlformats-officedocument.spreadsheetml.sheet',
      'application/vnd.ms-excel.sheet.macroEnabled.12',
      'application/vnd.ms-excel.sheet.binary.macroEnabled.12',
      'application/vnd.openxmlformats-officedocument.spreadsheetml.template',
      'application/vnd.ms-excel.template.macroEnabled.12',
      'application/vnd.ms-excel.addin.macroEnabled.12',
      'application/vnd.ms-powerpoint',
      'application/vnd.openxmlformats-officedocument.presentationml.presentation',
      'application/vnd.ms-powerpoint.presentation.macroEnabled.12',
      'application/vnd.openxmlformats-officedocument.presentationml.slideShow',
      'application/vnd.ms-powerpoint.slideShow.macroEnabled.12',
      'application/vnd.openxmlformats-officedocument.presentationml.template',
      'application/vnd.ms-powerpoint.template.macroEnabled.12',
      'application/rtf', 'application/vnd.oasis.opendocument.text',
      'application/vnd.oasis.opendocument.spreadsheet',
      'application/vnd.oasis.opendocument.presentation',
      'application/vnd.oasis.opendocument.text-template',
      'application/vnd.oasis.opendocument.spreadsheet-template',
      'application/vnd.oasis.opendocument.presentation-template',
      'application/epub+zip',
    ],
  },
};

export const FILE_TYPE_FILTERS = [
  { id: 'all', label: 'All types' },
  ...Object.entries(GROUPS).map(([id, group]) => ({ id, label: group.label })),
];

export function fileTypeMime(id) {
  return GROUPS[id]?.mime.join(',') || '';
}

export function fileTypeMatches(item, id) {
  if (id === 'all') return true;
  if (id === 'folders') return Boolean(item?.isDir);
  const contentType = item?.contentType?.split(';', 1)[0].trim().toLowerCase();
  if (!contentType) return false;
  return fileTypeMime(id).split(',').some((mime) => mime.toLowerCase() === contentType);
}
