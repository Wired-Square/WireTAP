// Copyright 2026 Wired Square Pty Ltd

import { useEffect, useRef, useState } from "react";
import { catalogFileState } from "../api/catalog";
import { tlog } from "../api/settings";
import type { CatalogFileState } from "../generated/CatalogFileState";
import { MsgType, decodeWsJson, type CatalogChanged } from "../services/wsProtocol";
import { wsTransport } from "../services/wsTransport";
import { normalisePath } from "../utils/catalogUtils";

const NOTHING_WRONG: CatalogFileState = { error: null, unsupportedFormat: null };

/**
 * Follow the catalogue file an app is using: `reload` runs when its contents change to
 * something that loads. Returns the file's state; while it will not load, the app keeps
 * what it last loaded.
 */
export function useCatalogReload(catalogPath: string | null, reload: (path: string) => Promise<void>): CatalogFileState {
  const [state, setState] = useState(NOTHING_WRONG);
  const latest = useRef(reload);
  latest.current = reload;

  useEffect(() => {
    setState(NOTHING_WRONG);
    if (!catalogPath) return;

    let current = true;
    let changes = 0;
    let reloads = Promise.resolve();

    const follow = (next: CatalogFileState) => {
      changes++;
      setState(next);
      if (next.error) return;
      // One at a time, so that a slow older load cannot finish over a newer one.
      reloads = reloads
        .then(() => (current ? latest.current(catalogPath) : undefined))
        .catch((e) => tlog.info(`[useCatalogReload] ${catalogPath} not reloaded: ${e}`));
    };
    const check = (apply: (next: CatalogFileState) => void) => {
      const asked = changes;
      catalogFileState(catalogPath)
        .then((next) => {
          if (current && changes === asked) apply(next);
        })
        .catch((e) => tlog.debug(`[useCatalogReload] ${catalogPath} not checked: ${e}`));
    };

    check(setState);
    const offChanged = wsTransport.onGlobalMessage(MsgType.CatalogChanged, (_payload, raw) => {
      const changed = decodeWsJson<CatalogChanged>(raw);
      if (normalisePath(changed.path) === normalisePath(catalogPath)) follow(changed.state);
    });
    const offReconnect = wsTransport.onReconnect(() => check(follow));
    return () => {
      current = false;
      offChanged();
      offReconnect();
    };
  }, [catalogPath]);

  return state;
}
