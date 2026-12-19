<script>
  import {
    Folder,
    FileText,
    Image as ImageIcon,
    FileArchive,
    FileCode,
    FileSpreadsheet,
    FileVideo,
    FileAudio,
    FileTerminal,
  } from 'lucide-svelte';

  let { item, size = 15, isImage = null } = $props();

  function fileIconKind(name) {
    if (/\.(png|jpe?g|gif|webp|bmp|svg)$/i.test(name)) return 'image';
    if (/\.(zip|rar|7z|tar|gz|bz2|xz|tgz)$/i.test(name)) return 'archive';
    if (/\.(xlsx?|csv|ods)$/i.test(name)) return 'sheet';
    if (/\.(mp4|mkv|avi|mov|webm)$/i.test(name)) return 'video';
    if (/\.(mp3|wav|flac|ogg|m4a)$/i.test(name)) return 'audio';
    if (/\.(exe|msi|apk|dmg|bin|appimage|sh|bat)$/i.test(name)) return 'exec';
    if (/\.(js|ts|rs|py|json|toml|yaml|yml|css|html|svelte|md|sql|xml)$/i.test(name)) return 'code';
    if (/\.(pdf)$/i.test(name)) return 'pdf';
    return 'doc';
  }

  let kind = $derived(item ? fileIconKind(item.name) : 'doc');
  let img = $derived(item && (kind === 'image' || (isImage && isImage(item))));
</script>

{#if item?.isDir}
  <Folder {size} strokeWidth={1.15} class="text-[var(--accent)] shrink-0" fill="currentColor" fill-opacity="0.12" />
{:else if img}
  <ImageIcon {size} class="text-emerald-500 shrink-0" />
{:else if kind === 'archive'}
  <FileArchive {size} class="text-amber-600 shrink-0" />
{:else if kind === 'sheet'}
  <FileSpreadsheet {size} class="text-emerald-600 shrink-0" />
{:else if kind === 'video'}
  <FileVideo {size} class="text-purple-500 shrink-0" />
{:else if kind === 'audio'}
  <FileAudio {size} class="text-pink-500 shrink-0" />
{:else if kind === 'exec'}
  <FileTerminal {size} class="text-slate-500 shrink-0" />
{:else if kind === 'code'}
  <FileCode {size} class="text-violet-500 shrink-0" />
{:else if kind === 'pdf'}
  <FileText {size} class="text-red-500 shrink-0" />
{:else}
  <FileText {size} class="text-[var(--text-secondary)] shrink-0" />
{/if}
