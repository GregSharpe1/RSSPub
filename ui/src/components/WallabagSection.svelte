<script lang="ts">
    import { onMount } from "svelte";
    import { api } from "../lib/api";

    let config = { enabled: false, base_url: "", username: "", password: "", client_id: "", client_secret: "", tag: "", unread_only: true, post_import_action: "none", regenerate_updated_entries: true };
    let message = "";
    let busy = false;
    let report: any = null;
    let publications: any[] = [];

    onMount(load);
    async function load() {
        try { const value = await api("/wallabag-config"); config = { ...config, ...value, tag: value.tag || "" }; publications = await api("/wallabag/publications"); } catch (error: any) { message = error.message; }
    }
    async function save() { busy = true; message = ""; try { await api("/wallabag-config", "POST", { ...config, tag: config.tag || null }); message = "Configuration saved."; } catch (error: any) { message = error.message; } finally { busy = false; } }
    async function test() { busy = true; try { const result = await api("/wallabag/test", "POST"); message = result.message; } catch (error: any) { message = error.message; } finally { busy = false; } }
    async function sync() { busy = true; try { report = await api("/wallabag/sync", "POST"); await load(); } catch (error: any) { message = error.message; } finally { busy = false; } }
    async function remove(id: number) { await api(`/wallabag/publications/${id}`, "DELETE"); await load(); }
</script>

<section class="card">
    <div class="card-header"><h2>Wallabag</h2></div>
    <div class="config-grid">
        <label class="form-group"><span>Enable Wallabag integration</span><input type="checkbox" bind:checked={config.enabled} /></label>
        <label class="form-group"><span>Wallabag URL</span><input bind:value={config.base_url} placeholder="https://app.wallabag.it" /></label>
        <label class="form-group"><span>Username</span><input bind:value={config.username} /></label>
        <label class="form-group"><span>Password</span><input type="password" bind:value={config.password} placeholder="Leave blank to preserve" /></label>
        <label class="form-group"><span>Client ID</span><input bind:value={config.client_id} /></label>
        <label class="form-group"><span>Client secret</span><input type="password" bind:value={config.client_secret} placeholder="Leave blank to preserve" /></label>
        <label class="form-group"><span>Required tag</span><input bind:value={config.tag} placeholder="All unread entries when empty" /></label>
        <label class="form-group"><span>After successful publication</span><select bind:value={config.post_import_action}><option value="none">Do nothing</option><option value="archive">Archive</option><option value="remove_tag">Remove tag</option><option value="archive_and_remove_tag">Archive and remove tag</option></select></label>
        <label class="form-group"><span>Unread entries only</span><input type="checkbox" bind:checked={config.unread_only} /></label>
        <label class="form-group"><span>Regenerate updated entries</span><input type="checkbox" bind:checked={config.regenerate_updated_entries} /></label>
    </div>
    <div class="config-actions"><button class="secondary-btn" on:click={test} disabled={busy}>Test connection</button><button class="add-btn-modern" on:click={save} disabled={busy}>Save settings</button><button class="add-btn-modern" on:click={sync} disabled={busy}>Synchronise now</button></div>
    {#if message}<p>{message}</p>{/if}
    {#if report}<p>Last sync: discovered {report.discovered}, matched {report.matched}, generated {report.generated}, skipped {report.skipped}, failed {report.failed}.</p>{/if}
    {#if publications.length}<h3>Publications</h3><ul>{#each publications.filter((item) => item.source_type === "wallabag") as publication}<li>{publication.title} <button class="delete-btn" on:click={() => remove(Number(publication.source_id))}>Delete</button></li>{/each}</ul>{/if}
</section>
