<script>
  import { CheckSquare, Square, Star, FolderOpen, Download, Pencil, FolderInput, Share2, Info, Trash2, RotateCcw } from 'lucide-svelte';
  import MenuPopup from './MenuPopup.svelte';

  let {
    x = 0,
    y = 0,
    item = null,
    isChecked = false,
    fileUrl,
    onToggleSelect,
    onToggleFav,
    onOpen,
    onRename,
    onMove,
    onShare,
    onDetails,
    onDelete,
    onRestore,
    onPermanentDelete,
    trash = false,
    onClose,
  } = $props();

  let menuItems = $derived.by(() => {
    if (!item) return [];
    if (trash) {
      return [
        {
          label: isChecked ? 'Deselect' : 'Select',
          icon: isChecked ? CheckSquare : Square,
          onSelect: () => onToggleSelect?.(item),
        },
        { separator: true },
        {
          label: 'Restore',
          icon: RotateCcw,
          disabled: !item.originalPath,
          title: !item.originalPath ? 'The server did not provide a safe original path' : 'Restore to the original location',
          onSelect: () => onRestore?.([item]),
        },
        {
          label: 'Permanent delete',
          icon: Trash2,
          danger: true,
          onSelect: () => onPermanentDelete?.([item]),
        },
      ];
    }
    return [
      {
        label: isChecked ? 'Deselect' : 'Select',
        icon: isChecked ? CheckSquare : Square,
        onSelect: () => onToggleSelect?.(item),
      },
      { separator: true },
      {
        label: item.favorite ? 'Remove favorite' : 'Add to favorites',
        icon: Star,
        onSelect: () => onToggleFav?.(item),
      },
      { label: 'Open', icon: FolderOpen, onSelect: () => onOpen?.(item) },
      ...(!item.isDir ? [{
        label: 'Download',
        icon: Download,
        href: fileUrl(item),
        download: item.name,
      }] : []),
      { separator: true },
      { label: 'Rename', icon: Pencil, onSelect: () => onRename?.(item) },
      { label: 'Move', icon: FolderInput, onSelect: () => onMove?.(item) },
      { label: 'Share', icon: Share2, onSelect: () => onShare?.(item) },
      { label: 'Details', icon: Info, onSelect: () => onDetails?.(item) },
      { separator: true },
      { label: 'Delete', icon: Trash2, danger: true, onSelect: () => onDelete?.(item) },
    ];
  });
</script>

<MenuPopup {x} {y} items={menuItems} {onClose} />
