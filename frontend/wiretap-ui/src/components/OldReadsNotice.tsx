// Copyright 2026 Wired Square Pty Ltd

import { useState } from "react";
import { useTranslation } from "react-i18next";
import { catalogPolls, openCatalog } from "../api/catalog";
import { useSessionStore } from "../stores/sessionStore";
import { withAppError } from "../utils/appError";
import { Alert } from "./Alert";
import { Button } from "./Button";

interface OldReadsNoticeProps {
  sessionId: string | null;
  catalogPath: string | null;
  profileIds: string[];
  watchSource: (
    profileIds: string[],
    options: { modbusPollsJson: string; sessionIdOverride: string; catalogPath: string },
  ) => Promise<void>;
}

/** Under an app's top bar while its Modbus session runs on reads the catalogue has since changed. */
export default function OldReadsNotice({ sessionId, catalogPath, profileIds, watchSource }: OldReadsNoticeProps) {
  const { t } = useTranslation("common");
  const outdated = useSessionStore((s) => (sessionId ? s.sessions[sessionId]?.readsOutdated : false));
  const [reopening, setReopening] = useState(false);
  if (!outdated || !sessionId || !catalogPath || profileIds.length === 0) return null;

  const reopen = async () => {
    setReopening(true);
    await withAppError(t("errors.connectTitle"), t("errors.startSessionFailed"), async () => {
      const polls = await catalogPolls(await openCatalog(catalogPath));
      await watchSource(profileIds, {
        modbusPollsJson: JSON.stringify(polls),
        sessionIdOverride: sessionId,
        catalogPath,
      });
    });
    setReopening(false);
  };

  return (
    <Alert
      tone="warning"
      size="sm"
      banner
      action={
        <Button size="sm" onClick={reopen} disabled={reopening}>
          {t("oldReads.reopen")}
        </Button>
      }
    >
      {t("oldReads.message")}
    </Alert>
  );
}
