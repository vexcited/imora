// gallery's error page: the logo back to photos, the message with its http code and stack, a copy
// button, and where to get help.

import { Title } from "@solidjs/meta";
import { createSignal, Show } from "solid-js";
import IconAlarm from "~icons/tabler/alert-octagon";
import IconBug from "~icons/tabler/bug";
import IconCheck from "~icons/tabler/check";
import IconCopy from "~icons/tabler/copy";
import IconNews from "~icons/tabler/news";

import { ApiError } from "../api";
import Logo from "./Logo";

const REPOSITORY = "https://code.vexcited.com/imora/imora";

export type PageError = { message: string; code?: string | number; stack?: string };

/** what the page shows of something thrown while rendering. */
export function describeError(error: unknown): PageError {
  if (error instanceof ApiError) return { message: error.message, code: error.status, stack: error.stack };
  if (error instanceof Error) return { message: error.message || error.name, code: 500, stack: error.stack };
  return { message: String(error), code: 500 };
}

export default function ErrorPage(props: { error: PageError; onRetry?: () => void }) {
  const [copied, setCopied] = createSignal(false);

  // gallery copies `message - code`, then the stack.
  const copy = async () => {
    const { message, code, stack } = props.error;
    await navigator.clipboard.writeText(`${message} - ${code}\n${stack}`);
    setCopied(true);
    setTimeout(() => setCopied(false), 1600);
  };

  return (
    <div class="flex min-h-dvh flex-col">
      <Title>Error · Imora</Title>
      <header class="flex items-center border-b border-hairline px-6 py-4 dark:border-hairline-dark">
        <a class="flex items-center gap-2 text-[15px] font-semibold" href="/photos" aria-label="Imora">
          <Logo size={24} />
          Imora
        </a>
      </header>
      <main class="grid flex-1 place-items-center bg-black/4 p-4 dark:bg-black/30">
        <div class="surface flex w-full max-w-2xl flex-col gap-5 p-6">
          <div class="flex items-start justify-between gap-6">
            <h1 class="display flex items-center gap-3 text-2xl">
              <IconAlarm class="size-8 shrink-0 text-danger dark:text-danger-dark" />
              Something went wrong
            </h1>
            <button class="btn-quiet size-10 shrink-0 px-0" aria-label="Copy error" onClick={() => void copy()}>
              <Show when={copied()} fallback={<IconCopy class="size-5" />}>
                <IconCheck class="size-5" />
              </Show>
            </button>
          </div>
          <p class="text-danger dark:text-danger-dark">
            {props.error.message}
            <Show when={props.error.code !== undefined}> (HTTP {props.error.code})</Show>
          </p>
          <Show when={props.error.stack}>
            <div class="flex flex-col gap-1.5">
              <label class="text-[13px] font-medium muted" for="stacktrace">
                Stack trace
              </label>
              <pre
                id="stacktrace"
                class="max-h-72 overflow-auto rounded-xl bg-well p-3 text-xs leading-relaxed dark:bg-panel-raised"
              >
                {props.error.stack}
              </pre>
            </div>
          </Show>
          <div class="flex flex-wrap items-center gap-2 border-t border-hairline pt-4 dark:border-hairline-dark">
            <Show when={props.onRetry}>
              <button class="btn-primary" onClick={() => props.onRetry?.()}>
                Try again
              </button>
            </Show>
            <a class="btn-quiet" href={`${REPOSITORY}/issues`} target="_blank" rel="noreferrer">
              <IconBug class="size-4.5" />
              Get help
            </a>
            <a class="btn-quiet" href={`${REPOSITORY}/releases`} target="_blank" rel="noreferrer">
              <IconNews class="size-4.5" />
              Read changelog
            </a>
          </div>
        </div>
      </main>
    </div>
  );
}
