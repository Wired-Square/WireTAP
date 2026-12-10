// ui/src/components/UdsOutcome.tsx

import { useTranslation } from "react-i18next";
import type { TFunction } from "i18next";
import { textDanger, textDataAmber, textDataGreen, textMuted } from "../styles";
import type { UdsExchange } from "../api/uds";

function outcomeText(exchange: UdsExchange, t: TFunction): { text: string; className: string } {
  const { outcome } = exchange.transaction;
  switch (outcome.kind) {
    case "answered":
      return exchange.negative
        ? { text: t("udsConversations.outcome.negative", { code: exchange.negative }), className: textDataAmber }
        : { text: t("udsConversations.outcome.positive"), className: textDataGreen };
    case "malformed":
      return { text: t("udsConversations.outcome.malformed"), className: textDanger };
    case "timedOut":
      return { text: t("udsConversations.outcome.timedOut"), className: textDanger };
    default:
      return { text: t(`udsConversations.outcome.${outcome.kind}`), className: textMuted };
  }
}

/** How a UDS request ended, as Discovery's transcript and the Decoder's UDS tab say it. */
export function UdsOutcome({ exchange }: { exchange: UdsExchange }) {
  const { t } = useTranslation("discovery");
  const { text, className } = outcomeText(exchange, t);
  const { pendingResponses } = exchange.transaction;
  const refusal = exchange.catalogued?.refusal;
  return (
    <span className={className}>
      {text}
      {refusal && <span className={textMuted}> {t("udsConversations.catalogueRefusal", { name: refusal })}</span>}
      {pendingResponses > 0 && (
        <span className={textMuted}> {t("udsConversations.pendingResponses", { count: pendingResponses })}</span>
      )}
    </span>
  );
}
