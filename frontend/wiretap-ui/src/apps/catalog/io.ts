// ui/src/apps/catalog/io.ts

import { openCatalog, saveCatalog, pickCatalogToOpen as pickCatalogToOpenApi, pickCatalogToSave } from "../../api";
import { migrateCatalog, type CatalogMigration } from "../../api/catalog";
import { tlog } from "../../api/settings";

/**
 * Read a catalogue from disk and run any schema migration in Rust. Returns the
 * on-disk `original` (the diff baseline) alongside the migration result. The
 * caller loads `migration.toml` as the working buffer when `migration.changed`,
 * so a previously silent in-memory upgrade surfaces as a saveable diff. The
 * migration is best-effort: a backend hiccup falls back to opening the file as-is.
 * A format this version doesn't know is no hiccup: `migration.unsupportedFormat` says so.
 */
export async function openCatalogWithMigration(
  path: string,
): Promise<{ original: string; migration: CatalogMigration }> {
  const original = await openCatalog(path);
  try {
    return { original, migration: await migrateCatalog(original) };
  } catch (e) {
    tlog.info(`[catalog] migration check failed, opening as-is: ${e}`);
    return { original, migration: { changed: false, toml: original, summary: [] } };
  }
}

export async function saveCatalogAtPath(path: string, content: string): Promise<void> {
  await saveCatalog(path, content);
}

export async function pickCatalogToOpen(defaultDir?: string): Promise<string | null> {
  return await pickCatalogToOpenApi(defaultDir);
}

export async function pickCatalogSavePath(defaultPath?: string): Promise<string | null> {
  return await pickCatalogToSave(defaultPath);
}
