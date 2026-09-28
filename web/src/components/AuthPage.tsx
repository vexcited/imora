// the frame of the pages before the app: sign in, registration, the forced password change.

import { Title } from "@solidjs/meta";
import type { JSX } from "@solidjs/web";

import Logo from "./Logo";

export default function AuthPage(props: { title: string; heading: string; children: JSX.Element }) {
  return (
    <main class="relative grid min-h-screen place-items-center overflow-hidden px-4 py-12">
      <Title>{props.title} · Imora</Title>
      <div
        class="pointer-events-none absolute inset-x-0 top-0 h-[36rem] bg-[radial-gradient(ellipse_at_top,rgba(171,115,242,0.22),transparent_65%)]"
        aria-hidden="true"
      />
      <div class="relative flex w-full max-w-[380px] flex-col items-center">
        <Logo size={64} />
        <h1 class="display mt-7 text-center text-[40px] leading-tight">{props.heading}</h1>
        <div class="mt-4 w-full">{props.children}</div>
      </div>
    </main>
  );
}
