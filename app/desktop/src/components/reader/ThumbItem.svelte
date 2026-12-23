<script lang="ts">
  import { pageUrl } from "../../lib/api";

  interface Props {
    page: number;
    widthPt: number;
    heightPt: number;
    active: boolean;
    onSelect: (page: number) => void;
    epoch?: number;
  }

  let { page, widthPt, heightPt, active, onSelect, epoch = 0 }: Props = $props();

  let url = $state<string | null>(null);
  let failed = $state(false);
  let rootEl: HTMLElement | undefined = $state();
  let loaded = false;
  let retried = false;

  async function load() {
    try {
      const next = await pageUrl(page, 0.5, 0, 3);
      url = next;
      failed = false;
      loaded = true;
    } catch {
      failed = true;
    }
  }

  function onImgError() {
    // Stale-epoch drop (404): regenerate a fresh URL once before giving up.
    if (!retried) {
      retried = true;
      void load();
    } else {
      failed = true;
      url = null;
    }
  }

  // Lazy-load when the thumbnail scrolls near the sidebar viewport.
  $effect(() => {
    if (!rootEl || url || failed) return;
    const observer = new IntersectionObserver(
      (entries) => {
        if (entries.some((e) => e.isIntersecting)) {
          observer.disconnect();
          void load();
        }
      },
      { rootMargin: "300px" },
    );
    observer.observe(rootEl);
    return () => {
      observer.disconnect();
    };
  });

  // After an epoch bump, regenerate the URL (old one embeds a stale epoch).
  $effect(() => {
    void epoch;
    if (loaded) void load();
  });
</script>

<button
  bind:this={rootEl}
  class="thumb"
  class:active
  data-active={active}
  onclick={() => onSelect(page)}
  aria-label="Page {page + 1}"
>
  <span class="thumb-img" style="aspect-ratio: {widthPt} / {heightPt}">
    {#if url}
      <img src={url} alt="" draggable="false" onerror={onImgError} />
    {:else if failed}
      <span class="thumb-loading">✕</span>
    {:else}
      <span class="thumb-loading">{page + 1}</span>
    {/if}
  </span>
  <span class="thumb-label">{page + 1}</span>
</button>

<style>
  .thumb {
    all: unset;
    cursor: pointer;
    display: flex;
    flex-direction: column;
    align-items: center;
    gap: 3px;
    border-radius: 6px;
    padding: 5px 3px;
    width: 100%;
    box-sizing: border-box;
  }
  .thumb:hover {
    background: color-mix(in srgb, var(--ink) 6%, transparent);
  }
  .thumb.active {
    background: var(--accent-soft);
    outline: 1px solid var(--accent);
  }
  .thumb-img {
    width: 100%;
    background: #fff;
    border-radius: 2px;
    box-shadow: 0 1px 5px rgba(0, 0, 0, 0.3);
    display: grid;
    place-items: center;
    overflow: hidden;
    color: #888;
    font-size: 13px;
  }
  .thumb-img img {
    width: 100%;
    height: 100%;
    object-fit: contain;
    display: block;
  }
  .thumb-label {
    font-size: 10px;
    color: var(--ink-faint);
  }
</style>
