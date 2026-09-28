import IconUpload from "~icons/tabler/cloud-upload";

import LibraryPage from "../timeline/LibraryPage";
import { pickFiles, uploadFiles } from "../upload/uploads";

// the same options gallery's photos page sends.
export default function Photos() {
  return (
    <LibraryPage
      title="Photos"
      base="/photos"
      stacking
      locating
      filterable
      options={(userId) => ({
        userId,
        visibility: "timeline",
        withStacked: true,
        withPartners: true,
        withSharedSpaces: true,
      })}
      empty={
        <div class="flex h-full items-center justify-center p-6">
          <button
            class="flex w-full max-w-md flex-col items-center gap-4 rounded-3xl border-2 border-dashed border-hairline px-6 py-14 text-center transition hover:(border-amethyst bg-amethyst/5) dark:border-hairline-dark"
            onClick={() => void pickFiles().then((files) => uploadFiles(files))}
          >
            <IconUpload class="size-12 text-grape dark:text-wisteria" />
            <span class="display text-xl">Click to upload your first photo</span>
            <span class="text-[15px] muted">Or drop files anywhere on this page.</span>
          </button>
        </div>
      }
    />
  );
}
