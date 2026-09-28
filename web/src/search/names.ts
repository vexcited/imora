import { albums } from "../albums/api";
import { people } from "../people/api";
import { search, type SearchTerms } from "./api";

/** the names chips show for the people, tags and albums `terms` filter by. */
export async function resolveNames(terms: SearchTerms) {
  const names: Record<string, string> = {};
  await Promise.all([
    ...(terms.personIds ?? []).map(async (token) => {
      const person = await people.get(token.split(":").pop()!).catch(() => undefined);
      if (person) names[token] = person.name || "Unnamed person";
    }),
    terms.tagIds?.length
      ? search.tags().then(
          (tags) => tags.forEach((tag) => (names[tag.id] = tag.value)),
          () => undefined,
        )
      : undefined,
    ...(terms.albumIds ?? []).map(async (id) => {
      const album = await albums.get(id).catch(() => undefined);
      if (album) names[id] = album.albumName || "Untitled album";
    }),
  ]);
  return names;
}
