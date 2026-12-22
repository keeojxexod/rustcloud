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
    const currentItem = item;
    if (!currentItem) return [];
    if (trash) {
      return [
        {
          label: isChecked ? 'Deselect' : 'Select',
          icon: isChecked ? CheckSquare : Square,
          onSelect: () => onToggleSelect?.(currentItem),
        },
        { separator: true },
        {
          label: 'Restore',
          icon: RotateCcw,
          disabled: !currentItem.originalPath,
          title: !currentItem.originalPath ? 'The server did not provide a safe original path' : 'Restore to the original location',
          onSelect: () => onRestore?.([currentItem]),
        },
        {
          label: 'Permanent delete',
          icon: Trash2,
          danger: true,
          onSelect: () => onPermanentDelete?.([currentItem]),
        },
      ];
    }
    return [
      {
        label: isChecked ? 'Deselect' : 'Select',
        icon: isChecked ? CheckSquare : Square,
        onSelect: () => onToggleSelect?.(currentItem),
      },
      { separator: true },
      {
        label: currentItem.favorite ? 'Remove favorite' : 'Add to favorites',
        icon: Star,
        onSelect: () => onToggleFav?.(currentItem),
      },
      { label: 'Open', icon: FolderOpen, onSelect: () => onOpen?.(currentItem) },
      ...(!currentItem.isDir ? [{
        label: 'Download',
        icon: Download,
        href: fileUrl(currentItem),
        download: currentItem.name,
      }] : []),
      { separator: true },
      { label: 'Rename', icon: Pencil, onSelect: () => onRename?.(currentItem) },
      { label: 'Move', icon: FolderInput, onSelect: () => onMove?.(currentItem) },
      { label: 'Share', icon: Share2, onSelect: () => onShare?.(currentItem) },
      { label: 'Details', icon: Info, onSelect: () => onDetails?.(currentItem) },
      { separator: true },
      { label: 'Delete', icon: Trash2, danger: true, onSelect: () => onDelete?.(currentItem) },
    ];
  });
</script>

<MenuPopup {x} {y} items={menuItems} {onClose} />
