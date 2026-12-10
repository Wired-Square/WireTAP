// ui/src/apps/discovery/views/tools/UdsConversationsResultView.tsx

import { useState, type ReactNode } from "react";
import { useTranslation } from "react-i18next";
import { Loader2, RefreshCw, Stethoscope, X } from "lucide-react";
import {
  bgDataView,
  borderDivider,
  captionMuted,
  emptyStateContainer,
  emptyStateDescription,
  emptyStateHeading,
  emptyStateText,
  iconSm,
  sectionHeaderText,
  textMuted,
  textPrimary,
} from "../../../../styles";
import { Alert } from "../../../../components/Alert";
import { Badge, type BadgeTone } from "../../../../components/Badge";
import { Button, IconButton } from "../../../../components/Button";
import { Card } from "../../../../components/Card";
import { Table } from "../../../../components/Table";
import { UdsOutcome } from "../../../../components/UdsOutcome";
import { useFrameIdFormat } from "../../../../hooks/useFrameIdFormat";
import { byteToHex } from "../../../../utils/byteUtils";
import { formatDeltaUs, formatHumanUs } from "../../../../utils/timeFormat";
import type {
  UdsBusConversation,
  UdsCatalogued,
  UdsChannel,
  UdsEndpoint,
  UdsExchange,
  UdsSafety,
  UdsTraffic,
  UdsUnsettledId,
} from "../../../../api/uds";
import { useDiscoveryToolboxStore, type UdsConversationsResult } from "../../../../stores/discoveryToolboxStore";

type Props = {
  result: UdsConversationsResult;
  useLocalTimezone: boolean;
  onClose: () => void;
};

const SAFETY_TONES: Record<UdsSafety, BadgeTone> = {
  readOnly: "success",
  stateChanging: "warning",
  destructive: "danger",
};

const spacedHex = (bytes: number[]) => bytes.map(byteToHex).join(" ");

const withUnit = (value: string, unit: string | null) => (unit ? `${value} ${unit}` : value);

export default function UdsConversationsResultView({ result, useLocalTimezone, onClose }: Props) {
  const { t } = useTranslation("discovery");
  const refresh = () => useDiscoveryToolboxStore.getState().runUdsConversations(result.window);
  const newest = result.window.newest;

  return (
    <div className={`flex flex-col flex-1 min-h-0 ${bgDataView}`}>
      <div className={`flex items-center justify-between gap-3 px-4 py-2 ${borderDivider}`}>
        <div className="flex items-baseline gap-3 min-w-0">
          <h3 className={`text-sm font-medium ${textPrimary}`}>{t("udsConversations.title")}</h3>
          <span className={captionMuted}>
            {newest === undefined ? t("udsConversations.wholeCapture") : t("udsConversations.newestFrames", { count: newest })}
          </span>
          {result.state === "ready" && result.catalog && (
            <span className={captionMuted}>{t("udsConversations.namedBy", { catalog: result.catalog })}</span>
          )}
        </div>
        <div className="flex items-center gap-1">
          <IconButton size="sm" label={t("udsConversations.refresh")} onClick={refresh} disabled={result.state === "loading"}>
            <RefreshCw className={iconSm} />
          </IconButton>
          <IconButton size="sm" label={t("udsConversations.close")} onClick={onClose}>
            <X className={iconSm} />
          </IconButton>
        </div>
      </div>

      {result.state === "loading" && (
        <EmptyState
          icon={<Loader2 className={`w-12 h-12 ${textMuted} animate-spin`} />}
          heading={t("udsConversations.loading")}
        />
      )}

      {result.state === "failed" && (
        <div className="p-4">
          <Alert
            tone="danger"
            action={
              <Button variant="link" tone="danger" size="sm" onClick={refresh}>
                {t("udsConversations.retry")}
              </Button>
            }
          >
            <div className="font-medium">{t("udsConversations.failed")}</div>
            <div className="text-xs">{result.error}</div>
          </Alert>
        </div>
      )}

      {result.state === "ready" && (
        <Traffic traffic={result.traffic} useLocalTimezone={useLocalTimezone} />
      )}
    </div>
  );
}

function EmptyState({ icon, heading, description }: { icon: ReactNode; heading: string; description?: string }) {
  return (
    <div className={emptyStateContainer}>
      {icon}
      <div className={emptyStateText}>
        <p className={emptyStateHeading}>{heading}</p>
        {description && <p className={emptyStateDescription}>{description}</p>}
      </div>
    </div>
  );
}

function Traffic({ traffic, useLocalTimezone }: { traffic: UdsTraffic; useLocalTimezone: boolean }) {
  const { t } = useTranslation("discovery");
  const [selected, setSelected] = useState(0);
  const { conversations, unsettled } = traffic;

  if (conversations.length === 0 && unsettled.length === 0) {
    return (
      <EmptyState
        icon={<Stethoscope className={`w-12 h-12 ${textMuted}`} />}
        heading={t("udsConversations.empty")}
        description={t("udsConversations.emptyDescription")}
      />
    );
  }

  const conversation = conversations[selected];
  return (
    <div className="flex-1 min-h-0 overflow-auto p-4 space-y-4">
      <section className="space-y-2">
        <h4 className={sectionHeaderText}>{t("udsConversations.conversations")}</h4>
        {conversations.length === 0 ? (
          <p className={captionMuted}>{t("udsConversations.noneSettled")}</p>
        ) : (
          <ConversationTable conversations={conversations} selected={selected} onSelect={setSelected} />
        )}
      </section>

      {unsettled.length > 0 && <UnsettledCard unsettled={unsettled} />}

      {conversation && <Transcript conversation={conversation} useLocalTimezone={useLocalTimezone} />}
    </div>
  );
}

function Endpoint({ endpoint, extended }: { endpoint: UdsEndpoint; extended: boolean }) {
  const { t } = useTranslation("discovery");
  const { format } = useFrameIdFormat();
  const id = format(endpoint.id, extended);
  return (
    <>
      {endpoint.addressByte === null
        ? id
        : t("udsConversations.withAddressByte", { id, byte: byteToHex(endpoint.addressByte) })}
    </>
  );
}

function ConversationTable({
  conversations,
  selected,
  onSelect,
}: {
  conversations: UdsBusConversation[];
  selected: number;
  onSelect: (index: number) => void;
}) {
  const { t } = useTranslation("discovery");
  const tunnels = conversations.some((c) => c.channel);
  return (
    <Card padding="none" className="overflow-hidden">
      <Table hover>
        <thead>
          <tr>
            <th>{t("udsConversations.bus")}</th>
            <th>{t("udsConversations.tester")}</th>
            <th>{t("udsConversations.ecu")}</th>
            <th className="text-right">{t("udsConversations.exchanges")}</th>
            <th className="text-right">{t("udsConversations.negative")}</th>
            <th className="text-right">{t("udsConversations.pending")}</th>
            <th className="text-right">{t("udsConversations.flowControlled")}</th>
            {tunnels && <th>{t("udsConversations.tunnel")}</th>}
          </tr>
        </thead>
        <tbody>
          {conversations.map(({ bus, parties, channel }, index) => (
            <tr
              key={`${bus}:${parties.tester.id}:${parties.ecu.id}`}
              aria-current={index === selected ? "true" : undefined}
              className="cursor-pointer"
              tabIndex={0}
              onClick={() => onSelect(index)}
              onKeyDown={(e) => e.key === "Enter" && onSelect(index)}
            >
              <td>{bus}</td>
              <td className="font-mono"><Endpoint endpoint={parties.tester} extended={parties.extended} /></td>
              <td className="font-mono"><Endpoint endpoint={parties.ecu} extended={parties.extended} /></td>
              <td className="text-right">{parties.exchanges}</td>
              <td className="text-right">{parties.negative}</td>
              <td className="text-right">{parties.pending}</td>
              <td className="text-right">
                {t("udsConversations.flowControlledCounts", {
                  requests: parties.flowControlledRequests,
                  responses: parties.flowControlledResponses,
                })}
              </td>
              {tunnels && <td>{channel && <Tunnel channel={channel} />}</td>}
            </tr>
          ))}
        </tbody>
      </Table>
    </Card>
  );
}

function Tunnel({ channel }: { channel: UdsChannel }) {
  const { t } = useTranslation("discovery");
  return (
    <div className="flex items-center gap-1">
      <span>{channel.node ?? channel.key}</span>
      {!channel.detected && (
        <Badge tone="primary" size="sm" title={t("udsConversations.declaredDescription")}>
          {t("udsConversations.declared")}
        </Badge>
      )}
    </div>
  );
}

function UnsettledCard({ unsettled }: { unsettled: UdsUnsettledId[] }) {
  const { t } = useTranslation("discovery");
  return (
    <Card tone="warning" padding="sm" className="space-y-2">
      <h4 className={sectionHeaderText}>{t("udsConversations.unsettled")}</h4>
      <p className="text-xs">{t("udsConversations.unsettledDescription")}</p>
      <Table>
        <thead>
          <tr>
            <th>{t("udsConversations.bus")}</th>
            <th>{t("udsConversations.id")}</th>
            <th>{t("udsConversations.role")}</th>
            <th>{t("udsConversations.possiblePartners")}</th>
          </tr>
        </thead>
        <tbody>
          {unsettled.map(({ bus, unsettled: u }) => (
            <tr key={`${bus}:${u.side}:${u.endpoint.id}:${u.endpoint.addressByte}`}>
              <td>{bus}</td>
              <td className="font-mono"><Endpoint endpoint={u.endpoint} extended={u.extended} /></td>
              <td>{t(`udsConversations.side.${u.side}`)}</td>
              <td>
                <div className="flex flex-wrap gap-1">
                  {u.candidates.map((candidate) => (
                    <Badge key={`${candidate.id}:${candidate.addressByte}`} variant="outline" size="sm" mono>
                      <Endpoint endpoint={candidate} extended={u.extended} />
                    </Badge>
                  ))}
                </div>
              </td>
            </tr>
          ))}
        </tbody>
      </Table>
    </Card>
  );
}

function Transcript({ conversation, useLocalTimezone }: { conversation: UdsBusConversation; useLocalTimezone: boolean }) {
  const { t } = useTranslation("discovery");
  const { parties, transcript } = conversation;
  const catalogued = transcript.exchanges.some((e) => e.catalogued);
  return (
    <section className="space-y-2">
      <h4 className={sectionHeaderText}>
        {t("udsConversations.transcript")}{" "}
        <span className="font-mono">
          <Endpoint endpoint={parties.tester} extended={parties.extended} />
          {" → "}
          <Endpoint endpoint={parties.ecu} extended={parties.extended} />
        </span>
      </h4>
      <Card padding="none" className="overflow-hidden">
        <Table>
          <thead>
            <tr>
              <th>{t("udsConversations.time")}</th>
              <th>{t("udsConversations.request")}</th>
              <th>{t("udsConversations.service")}</th>
              <th>{t("udsConversations.safety")}</th>
              <th>{t("udsConversations.outcomeHeading")}</th>
              <th>{t("udsConversations.response")}</th>
              {catalogued && <th>{t("udsConversations.decoded")}</th>}
              <th className="text-right">{t("udsConversations.latency")}</th>
            </tr>
          </thead>
          <tbody>
            {transcript.exchanges.map((exchange, index) => {
              const { transaction } = exchange;
              const { outcome } = transaction;
              const answer = outcome.kind === "answered" || outcome.kind === "malformed" ? outcome : null;
              return (
                <tr key={index}>
                  <td className="font-mono whitespace-nowrap">{formatHumanUs(transaction.requestedAtUs, useLocalTimezone)}</td>
                  <td className="font-mono">{spacedHex(transaction.request)}</td>
                  <td>
                    <ServiceName exchange={exchange} />
                  </td>
                  <td>
                    <div className="flex flex-wrap gap-1">
                      <Badge tone={SAFETY_TONES[exchange.safety]} size="sm">
                        {t(`udsConversations.safetyClass.${exchange.safety}`)}
                      </Badge>
                      {exchange.catalogued?.declaredSafety && (
                        <Badge variant="outline" size="sm" title={t("udsConversations.declaredSafetyDescription")}>
                          {t("udsConversations.declaredSafety", {
                            class: t(`udsConversations.safetyClass.${exchange.catalogued.declaredSafety}`),
                          })}
                        </Badge>
                      )}
                    </div>
                  </td>
                  <td>
                    <UdsOutcome exchange={exchange} />
                  </td>
                  <td className="font-mono truncate max-w-56" title={answer ? spacedHex(answer.response) : undefined}>
                    {answer && spacedHex(answer.response)}
                  </td>
                  {catalogued && <td className="font-mono">{exchange.catalogued && decodedText(exchange.catalogued)}</td>}
                  <td className="text-right">{answer && formatDeltaUs(answer.latencyUs)}</td>
                </tr>
              );
            })}
          </tbody>
        </Table>
      </Card>
      {(transcript.unsolicited.length > 0 || transcript.notices.length > 0) && (
        <p className={captionMuted}>
          {[
            transcript.unsolicited.length > 0 && t("udsConversations.unsolicited", { count: transcript.unsolicited.length }),
            transcript.notices.length > 0 && t("udsConversations.notices", { count: transcript.notices.length }),
          ]
            .filter(Boolean)
            .join(" · ")}
        </p>
      )}
    </section>
  );
}

function ServiceName({ exchange }: { exchange: UdsExchange }) {
  const { t } = useTranslation("discovery");
  const c = exchange.catalogued;
  const names = c ? [c.frameName, c.service, c.session, c.securityLevel].filter(Boolean).join(" · ") : "";
  return (
    <>
      <div>{exchange.name || t("udsConversations.unnamed")}</div>
      {names && <div className={captionMuted}>{names}</div>}
    </>
  );
}

const decodedText = ({ records, dtcs }: UdsCatalogued) =>
  [
    ...records.flatMap((r) => r.signals.map((s) => `${s.name} ${withUnit(s.display, s.unit)}`)),
    ...dtcs.map((d) => d.name),
  ].join(", ");
