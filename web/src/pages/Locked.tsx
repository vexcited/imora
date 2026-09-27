import { useNavigate } from "@solidjs/router";
import { createSignal, onSettled, Show } from "solid-js";
import IconLock from "~icons/tabler/lock";

import Spinner from "../components/Spinner";
import { toast } from "../components/Toast";
import { account } from "../settings/api";
import LibraryPage from "../timeline/LibraryPage";

/** gallery's locked folder, it asks for the pin code first when the session is not unlocked. */
export default function Locked() {
  const navigate = useNavigate();
  const [ready, setReady] = createSignal(false);

  onSettled(() => {
    account
      .status()
      .then(({ isElevated, pinCode }) => {
        if (isElevated && pinCode) return setReady(true);
        const here = location.pathname + location.search;
        navigate(`/auth/pin-prompt?continue=${encodeURIComponent(here)}`, { replace: true });
      })
      .catch((error) => toast((error as Error).message));
  });

  const lock = async () => {
    try {
      await account.lock();
      navigate("/photos");
    } catch (error) {
      toast((error as Error).message);
    }
  };

  return (
    <Show when={ready()} fallback={<Spinner />}>
      <LibraryPage
        title="Locked folder"
        base="/locked"
        mode="locked"
        options={() => ({ visibility: "locked" })}
        leaves={(change) => change === "unlock" || change === "delete"}
        heading={(total) => (
          <div class="flex items-start justify-between gap-4 pb-2 pl-3 pr-8 pt-6 sm:(pl-7 pr-18)">
            <div>
              <h1 class="display text-3xl">Locked folder</h1>
              <p class="mt-1 text-[15px] muted">
                {total() === undefined
                  ? "Hidden from your library, searches and albums."
                  : `${total()!.toLocaleString()} ${total() === 1 ? "item" : "items"}, hidden from your library and searches.`}
              </p>
            </div>
            <button class="btn-secondary shrink-0 px-4 py-2 text-sm" onClick={lock}>
              <IconLock class="size-4.5" />
              Lock
            </button>
          </div>
        )}
        empty={
          <div class="mx-auto mt-16 max-w-sm px-4 text-center">
            <IconLock class="mx-auto size-12 muted" />
            <h2 class="display mt-4 text-2xl">Nothing here yet</h2>
            <p class="mt-2 text-[15px] leading-relaxed muted">
              Photos and videos in the locked folder are hidden and won't show up as you browse or search your library.
              Drop files here to upload them straight into it.
            </p>
          </div>
        }
      />
    </Show>
  );
}
