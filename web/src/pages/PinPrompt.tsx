import { Title } from "@solidjs/meta";
import { useNavigate, useSearchParams } from "@solidjs/router";
import { createSignal, onSettled, Show } from "solid-js";
import IconLock from "~icons/tabler/lock";
import IconLockOpen from "~icons/tabler/lock-open";
import IconLockPassword from "~icons/tabler/lock-password";

import { ApiError } from "../api";
import Alert from "../components/Alert";
import PinInput from "../components/PinInput";
import Spinner from "../components/Spinner";
import { account } from "../settings/api";

/** only paths on this site, so a crafted link cannot send someone elsewhere after unlocking. */
export function continueTo(value: string | string[] | undefined) {
  const path = Array.isArray(value) ? value[0] : value;
  return path?.startsWith("/") && !path.startsWith("//") ? path : "/locked";
}

/** gallery's pin prompt, unlocks the session for the locked folder or creates the first pin code. */
export default function PinPrompt() {
  const navigate = useNavigate();
  const [search] = useSearchParams();
  const [hasPin, setHasPin] = createSignal<boolean>();
  const [pin, setPin] = createSignal("");
  const [confirm, setConfirm] = createSignal("");
  const [bad, setBad] = createSignal(false);
  const [verified, setVerified] = createSignal(false);
  const [busy, setBusy] = createSignal(false);
  const [error, setError] = createSignal<string>();

  onSettled(() => {
    account
      .status()
      .then((status) => setHasPin(status.pinCode))
      .catch((error) => {
        if (error instanceof ApiError && error.status === 401) navigate("/auth/login", { replace: true });
        else setError((error as Error).message);
      });
  });

  const unlock = async (code: string) => {
    setBusy(true);
    try {
      await account.unlock(code);
      setBad(false);
      setVerified(true);
      await new Promise((resolve) => setTimeout(resolve, 1000));
      navigate(continueTo(search.continue), { replace: true });
    } catch {
      setBad(true);
      setPin("");
    } finally {
      setBusy(false);
    }
  };

  const create = async (event: SubmitEvent) => {
    event.preventDefault();
    if (pin() !== confirm()) return setError("The PIN codes do not match.");
    setBusy(true);
    setError(undefined);
    try {
      await account.setupPin(pin());
      setPin("");
      setConfirm("");
      setHasPin(true);
    } catch (error) {
      setError((error as Error).message);
    } finally {
      setBusy(false);
    }
  };

  return (
    <main class="relative grid min-h-screen place-items-center overflow-hidden px-4 py-12">
      <Title>PIN code verification · Imora</Title>
      <div
        class="pointer-events-none absolute inset-x-0 top-0 h-[36rem] bg-[radial-gradient(ellipse_at_top,rgba(171,115,242,0.22),transparent_65%)]"
        aria-hidden="true"
      />
      <div class="relative flex w-full max-w-[380px] flex-col items-center gap-6 text-center">
        <Show
          when={hasPin() !== undefined}
          fallback={
            <Show when={!error()} fallback={<Alert message={error()!} />}>
              <Spinner />
            </Show>
          }
        >
          <Show
            when={hasPin()}
            fallback={
              <>
                <IconLockPassword class="size-16 text-grape dark:text-wisteria" />
                <p class="text-[15px] leading-relaxed muted">
                  This is your first time accessing the locked folder. Create a PIN code to securely access this page.
                </p>
                <form class="flex w-full flex-col gap-5" onSubmit={create}>
                  <div class="flex flex-col gap-2">
                    <span class="text-sm font-medium">New PIN code</span>
                    <PinInput label="New PIN code" value={pin()} onChange={setPin} autofocus />
                  </div>
                  <div class="flex flex-col gap-2">
                    <span class="text-sm font-medium">Confirm PIN code</span>
                    <PinInput label="Confirm PIN code" value={confirm()} onChange={setConfirm} />
                  </div>
                  <Show when={error()}>{(message) => <Alert message={message()} />}</Show>
                  <button
                    class="btn-primary"
                    type="submit"
                    disabled={busy() || pin().length !== 6 || confirm().length !== 6}
                  >
                    Create PIN code
                  </button>
                </form>
              </>
            }
          >
            <Show
              when={verified()}
              fallback={
                <IconLock
                  class={["size-16", bad() ? "text-danger dark:text-danger-dark" : "text-grape dark:text-wisteria"]}
                />
              }
            >
              <IconLockOpen class="size-16 text-emerald-600 dark:text-emerald-400" />
            </Show>
            <p class="text-[15px] leading-relaxed muted">Enter your PIN code to access the locked folder.</p>
            <PinInput
              label="PIN code"
              value={pin()}
              onChange={(value) => (setBad(false), setPin(value))}
              onComplete={unlock}
              autofocus
              invalid={bad()}
              disabled={busy() || verified()}
            />
            <p class="h-5 text-sm text-danger dark:text-danger-dark" aria-live="polite">
              {bad() ? "Wrong PIN code" : ""}
            </p>
          </Show>
          <button class="btn-quiet" onClick={() => navigate("/photos")}>
            Cancel
          </button>
        </Show>
      </div>
    </main>
  );
}
