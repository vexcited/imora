import { api } from "../api";
import type { Asset } from "../viewer/api";

export type DuplicateGroup = { duplicateId: string; assets: Asset[]; suggestedKeepAssetIds: string[] };

export type ResolveResult = { id: string; success: boolean; error?: string; errorMessage?: string };

export type ResolveGroup = { duplicateId: string; keepAssetIds: string[]; trashAssetIds: string[] };

export const duplicates = {
  list: () => api<DuplicateGroup[]>("GET", "/duplicates"),
  resolve: (groups: ResolveGroup[]) => api<ResolveResult[]>("POST", "/duplicates/resolve", { groups }),
  /** keeps every photo of these groups, they stop being duplicates. */
  dismiss: (ids: string[]) => api<void>("DELETE", "/duplicates", { ids }),
  /** `updateAssets` with no duplicate group, after stacking a group. */
  clear: (ids: string[]) => api<void>("PUT", "/assets", { ids, duplicateId: null }),
};
