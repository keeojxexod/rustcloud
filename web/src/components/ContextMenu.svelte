<script>
  import { CheckSquare, Square, Star, FolderOpen, Download, Pencil, ClipboardList, Share2, Info, Trash2, RotateCcw } from 'lucide-svelte';
  import MenuPopup from './MenuPopup.svelte';

  let {
    x = 0,
    y = 0,
    item = null,
    isChecked = false,
    checkedCount = 0,
    allCheckedFavorite = false,
    fileUrl,
    onToggleSelect,
    onToggleFav,
    onBulkFavorite,
    onOpen,
    onRename,
    onMove,
    onBulkMove,
    onShare,
    onDetails,
    onDelete,
    onBulkDelete,
    onRestore,
    onPermanentDelete,
    trash = false,
    publicShare = false,
    canEdit = true,
    editDisabled = false,
    onClose,
  } = $props();

  let menuItems = $derived.by(() => {
    const currentItem = item;
    if (!currentItem) return [];
    if (trash) {
      if (checkedCount > 0) {
      return [
        {
          label: isChecked ? 'Deselect' : 'Select',
          icon: isChecked ? CheckSquare : Square,
          onSelect: () => onToggleSelect?.(currentItem),
        },
        { separator: true },
        {
          label: allCheckedFavorite ? 'Remove favorite' : 'Add to favorites',
          icon: Star,
          onSelect: () => onBulkFavorite?.(),
        },
        { separator: true },
        { label: 'Add to buffer', icon: ClipboardList, onSelect: (origin) => onBulkMove?.(origin) },
        { separator: true },
        { label: 'Delete', icon: Trash2, danger: true, onSelect: () => onBulkDelete?.() },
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
    if (checkedCount > 0) {
      return [
        {
          label: isChecked ? 'Deselect' : 'Select',
          icon: isChecked ? CheckSquare : Square,
          onSelect: () => onToggleSelect?.(currentItem),
        },
        ...(!publicShare ? [
          { separator: true },
          {
            label: allCheckedFavorite ? 'Remove favorite' : 'Add to favorites',
            icon: Star,
            onSelect: () => onBulkFavorite?.(),
          },
        ] : []),
        ...(canEdit ? [
          { separator: true },
          { label: 'Add to buffer', icon: ClipboardList, disabled: editDisabled, onSelect: (origin) => onBulkMove?.(origin) },
          { separator: true },
          { label: 'Delete', icon: Trash2, danger: true, disabled: editDisabled, onSelect: () => onBulkDelete?.() },
        ] : []),
      ];
    }
    return [
      {
        label: isChecked ? 'Deselect' : 'Select',
        icon: isChecked ? CheckSquare : Square,
        onSelect: () => onToggleSelect?.(currentItem),
      },
      { separator: true },
      ...(!publicShare ? [{
        label: currentItem.favorite ? 'Remove favorite' : 'Add to favorites',
        icon: Star,
        onSelect: () => onToggleFav?.(currentItem),
      }] : []),
      { label: 'Open', icon: FolderOpen, onSelect: () => onOpen?.(currentItem) },
      ...(!currentItem.isDir ? [{
        label: 'Download',
        icon: Download,
        href: fileUrl(currentItem),
        download: currentItem.name,
      }] : []),
      ...((canEdit || !publicShare) ? [{ separator: true }] : []),
      ...(canEdit ? [
        { label: 'Rename', icon: Pencil, disabled: editDisabled, onSelect: () => onRename?.(currentItem) },
        { label: 'Add to buffer', icon: ClipboardList, disabled: editDisabled, onSelect: (origin) => onMove?.(currentItem, origin) },
      ] : []),
      ...(!publicShare ? [
        { label: 'Share', icon: Share2, onSelect: () => onShare?.(currentItem) },
        { label: 'Details', icon: Info, onSelect: () => onDetails?.(currentItem) },
      ] : []),
      ...(canEdit ? [
        { separator: true },
        { label: 'Delete', icon: Trash2, danger: true, disabled: editDisabled, onSelect: () => onDelete?.(currentItem) },
      ] : []),
    ];
  });
</script>

<MenuPopup {x} {y} items={menuItems} {onClose} />
