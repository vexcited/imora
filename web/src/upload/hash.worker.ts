// sha-1 of a file, read in slices so large videos never sit in memory at once.
import { sha1 } from "@noble/hashes/legacy.js";
import { bytesToHex } from "@noble/hashes/utils.js";

const CHUNK = 5 * 1024 * 1024;

addEventListener("message", async (event: MessageEvent<File>) => {
  try {
    const file = event.data;
    const hasher = sha1.create();
    for (let offset = 0; offset < file.size; offset += CHUNK) {
      hasher.update(new Uint8Array(await file.slice(offset, offset + CHUNK).arrayBuffer()));
    }
    postMessage({ result: bytesToHex(hasher.digest()) });
  } catch (error) {
    postMessage({ error: error instanceof Error ? error.message : String(error) });
  }
});
