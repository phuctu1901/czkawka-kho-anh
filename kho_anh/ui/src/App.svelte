<script lang="ts">
  import { untrack } from 'svelte';
  import Dialogs from './lib/components/Dialogs.svelte';
  import { t } from './lib/i18n';
  import Sidebar from './lib/components/Sidebar.svelte';
  import Toasts from './lib/components/Toasts.svelte';
  import TopBar from './lib/components/TopBar.svelte';
  import { library } from './lib/stores/library.svelte';
  import { router } from './lib/stores/router.svelte';
  import { selection } from './lib/stores/selection.svelte';
  import { theme } from './lib/stores/theme.svelte';
  import { viewer } from './lib/stores/viewer.svelte';
  import AssetViewer from './lib/viewer/AssetViewer.svelte';
  import AlbumPage from './routes/AlbumPage.svelte';
  import AlbumsPage from './routes/AlbumsPage.svelte';
  import BackupPage from './routes/BackupPage.svelte';
  import BrokenPage from './routes/cleanup/BrokenPage.svelte';
  import GroupsPage from './routes/cleanup/GroupsPage.svelte';
  import OrganizePage from './routes/cleanup/OrganizePage.svelte';
  import ExplorePage from './routes/ExplorePage.svelte';
  import FavoritesPage from './routes/FavoritesPage.svelte';
  import IPhonePage from './routes/IPhonePage.svelte';
  import MapPage from './routes/MapPage.svelte';
  import PeoplePage from './routes/PeoplePage.svelte';
  import PersonPage from './routes/PersonPage.svelte';
  import PhotosPage from './routes/PhotosPage.svelte';
  import SearchPage from './routes/SearchPage.svelte';
  import SettingsPage from './routes/SettingsPage.svelte';
  import TrashPage from './routes/TrashPage.svelte';
  import Welcome from './routes/Welcome.svelte';

  theme.init();
  void library.init();

  const section = $derived(router.segments[0]);
  const sub = $derived(router.segments[1] ? Number(router.segments[1]) : null);
  const cleanupTool = $derived(router.segments[1]);

  // A selection belongs to the view it was made in.
  $effect(() => {
    void router.segments;
    untrack(() => {
      selection.clear();
      viewer.close();
    });
  });
</script>

{#if !library.ready}
  <div class="splash" role="status">
    <div class="spinner"></div>
    <p>{t.shell.starting}</p>
  </div>
{:else if library.roots.length === 0}
  <Welcome />
{:else}
  <div class="shell" class:drive-offline={(library.status?.offlineRoots.length ?? 0) > 0}>
    <TopBar />
    <div class="body">
      <Sidebar />
      <main id="main">
        {#if section === 'photos'}
          <PhotosPage />
        {:else if section === 'explore'}
          <ExplorePage />
        {:else if section === 'search'}
          <SearchPage query={router.query.get('q') ?? ''} />
        {:else if section === 'map'}
          <MapPage />
        {:else if section === 'people'}
          {#if sub != null && Number.isFinite(sub)}
            <PersonPage id={sub} />
          {:else}
            <PeoplePage />
          {/if}
        {:else if section === 'favorites'}
          <FavoritesPage />
        {:else if section === 'albums'}
          {#if sub != null && Number.isFinite(sub)}
            <AlbumPage id={sub} />
          {:else}
            <AlbumsPage />
          {/if}
        {:else if section === 'trash'}
          <TrashPage />
        {:else if section === 'cleanup'}
          {#if cleanupTool === 'similar'}
            <GroupsPage tool="similar" />
          {:else if cleanupTool === 'broken'}
            <BrokenPage />
          {:else if cleanupTool === 'organize'}
            <OrganizePage />
          {:else}
            <GroupsPage tool="duplicates" />
          {/if}
        {:else if section === 'iphone'}
          <IPhonePage />
        {:else if section === 'backup'}
          <BackupPage />
        {:else if section === 'settings'}
          <SettingsPage />
        {:else}
          <PhotosPage />
        {/if}
      </main>
    </div>
  </div>
{/if}

{#if viewer.asset}
  <AssetViewer />
{/if}
<Dialogs />
<Toasts />

<style>
  .splash {
    height: 100%;
    display: flex;
    flex-direction: column;
    align-items: center;
    justify-content: center;
    gap: 16px;
    color: var(--fg-muted);
  }
  .splash p {
    margin: 0;
  }
  .shell {
    height: 100%;
    display: flex;
    flex-direction: column;
  }
  .body {
    flex: 1;
    min-height: 0;
    display: flex;
  }
  main {
    flex: 1;
    min-width: 0;
    height: 100%;
    overflow: hidden;
  }
</style>
