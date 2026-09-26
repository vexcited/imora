import { Title } from "@solidjs/meta";

import Logo from "../components/Logo";

export default function NotFound() {
  return (
    <main class="grid min-h-screen place-items-center px-4">
      <Title>Not found · Imora</Title>
      <div class="flex max-w-sm flex-col items-center text-center">
        <Logo size={56} />
        <h1 class="display mt-7 text-4xl">Nothing here</h1>
        <p class="mt-3 text-[17px] muted">This page does not exist, or it has moved.</p>
        <a class="btn-primary mt-8" href="/photos">
          Back to photos
        </a>
      </div>
    </main>
  );
}
