<script lang="ts">
  import type { DocumentInfo } from "../../lib/api";
  import ThumbItem from "./ThumbItem.svelte";

  interface Props {
    info: DocumentInfo;
    currentPage: number;
    onSelect: (page: number) => void;
    /** Render epoch mirror; forwarded so thumb URLs regenerate after bumps. */
    epoch?: number;
  }

  let { info, currentPage, onSelect, epoch = 0 }: Props = $props();

  let listEl: HTMLElement | undefined = $state();

  // Keep the active thumbnail visible in the sidebar as the viewer moves.
  $effect(() => {
    void currentPage;
    void info.id;
    requestAnimationFrame(() => {
      listEl
        ?.querySelector('[data-active="true"]')
        ?.scrollIntoView({ block: "nearest" });
    });
  });
</script>

{#key info.id}
  <div class="thumbs" bind:this={listEl}>
    {#each info.page_sizes as size, page (page)}
      <ThumbItem
        {page}
        widthPt={size.width}
        heightPt={size.height}
        active={page === currentPage}
        {onSelect}
        {epoch}
      />
    {/each}
  </div>
{/key}

<style>
  .thumbs {
    display: grid;
    grid-template-columns: 1fr;
    gap: 12px;
    align-content: start;
    padding: 10px;
    overflow-y: auto;
    flex: 1;
    min-height: 0;
    box-sizing: border-box;
  }
</style>
