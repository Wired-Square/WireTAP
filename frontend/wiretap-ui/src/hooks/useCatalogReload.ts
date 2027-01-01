// Copyright 2026 Wired Square Pty Ltd

import { useEffect, useRef, useState } from "react";
import { catalogFileError } from "../api/catalog";
import { tlog } from "../api/settings";
import { MsgType, decodeWsJson, type CatalogChanged } from "../services/wsProtocol";
import { wsTransport } from "../services/wsTransport";
import { normalisePath } from "../utils/catalogUtils";

/**
 * Follow the catalogue file an app is using: `reload` runs when its contents change to
 * something that loads. Returns why the file will not load, or null; the app then keeps
 * what it last loaded.
 */
export function useCatalogReload(catalogPath: string | null, reload: (path: string) => Promise<void>): string | null {
  const [error, setError] = useState<string | null>(null);
  const latest = useRef(reload);
  latest.current = reload;

  useEffect(() => {
    setError(null);
    if (!catalogPath) return;

    let current = true;
    let changes = 0;
    let reloads = Promise.resolve();

    const follow = (reason: string | null) => {
      changes++;
      setError(reason);
      if (reason) return;
      // One at a time, so that a slow older load cannot finish over a newer one.
      reloads = reloads
        .then(() => (current ? latest.current(catalogPath) : undefined))
        .catch((e) => tlog.info(`[useCatalogReload] ${catalogPath} not reloaded: ${e}`));
    };
    const check = (apply: (reason: string | null) => void) => {
      const asked = changes;
      catalogFileError(catalogPath)
        .then((reason) => {
          if (current && changes === asked) apply(reason);
        })
        .catch((e) => tlog.debug(`[useCatalogReload] ${catalogPath} not checked: ${e}`));
    };

    check(setError);
    const offChanged = wsTransport.onGlobalMessage(MsgType.CatalogChanged, (_payload, raw) => {
      const changed = decodeWsJson<CatalogChanged>(raw);
      if (normalisePath(changed.path) === normalisePath(catalogPath)) follow(changed.error);
    });
    const offReconnect = wsTransport.onReconnect(() => check(follow));
    return () => {
      current = false;
      offChanged();
      offReconnect();
    };
  }, [catalogPath]);

  return error;
}
