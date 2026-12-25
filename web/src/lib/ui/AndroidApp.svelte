<script lang="ts">
  // Said once in a browser on Android: chorus is an app there too. It stays in Settings, Apps & passwords.
  import { ANDROID_APP, takesAndroidApp } from "../androidApp";
  import { inApp } from "../app";
  import { readStored, writeStored } from "../stored";
  import Strip from "./Strip.svelte";

  const KEY = "chorus.android.told";
  let open = $state(!inApp && takesAndroidApp(navigator.userAgent) && readStored(KEY)["told"] !== true);

  function putAway(): void {
    open = false;
    writeStored(KEY, { told: true });
  }
</script>

{#if open}
  <Strip {putAway}>chorus has an Android app: it keeps music on the phone and plays without a connection. <a href={ANDROID_APP}>Download it</a></Strip>
{/if}
