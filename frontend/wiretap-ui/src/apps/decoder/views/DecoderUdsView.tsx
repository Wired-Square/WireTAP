// Copyright 2026 Wired Square Pty Ltd

import { useTranslation } from "react-i18next";
import { emptyStateContainer, emptyStateText, sectionHeaderText } from "../../../styles";
import { Card } from "../../../components/Card";
import { Table } from "../../../components/Table";
import { UdsOutcome } from "../../../components/UdsOutcome";
import { formatDeltaUs, formatHumanUs } from "../../../utils/timeFormat";
import { formatProtocolFrameId } from "../../../utils/frameIds";
import { byteToHex } from "../../../utils/byteUtils";
import type { UdsFrameValues, UdsMessage } from "../../../stores/decoderStore";
import type { FrameIdFormat } from "../../../types/common";

interface DecoderUdsViewProps {
  messages: UdsMessage[];
  frames: Map<string, UdsFrameValues>;
  displayFrameIdFormat: FrameIdFormat;
  useLocalTimezone: boolean;
}

const spacedHex = (bytes: number[]) => bytes.map(byteToHex).join(" ");

const withUnit = (value: string, unit?: string | null) => (unit ? `${value} ${unit}` : value);

/** The Decoder's UDS tab: each UDS frame's latest values, then the exchanges newest first. */
export default function DecoderUdsView({ messages, frames, displayFrameIdFormat, useLocalTimezone }: DecoderUdsViewProps) {
  const { t } = useTranslation("decoder");

  if (messages.length === 0 && frames.size === 0) {
    return (
      <div className={emptyStateContainer}>
        <p className={emptyStateText}>{t("udsView.empty")}</p>
      </div>
    );
  }

  return (
    <div className="space-y-4">
      {frames.size > 0 && (
        <section className="space-y-2">
          <h4 className={sectionHeaderText}>{t("udsView.values")}</h4>
          <Card padding="none" className="overflow-hidden">
            <Table>
              <thead>
                <tr>
                  <th>{t("udsView.frame")}</th>
                  <th>{t("udsView.signal")}</th>
                  <th>{t("udsView.value")}</th>
                  <th>{t("udsView.updated")}</th>
                </tr>
              </thead>
              <tbody>
                {[...frames.values()].flatMap((frame) =>
                  frame.signals.map((signal, i) => (
                    <tr key={`${frame.frame}:${signal.name}`}>
                      <td>{i === 0 && (frame.name ?? frame.frame)}</td>
                      <td>{signal.name}</td>
                      <td className="font-mono">{withUnit(signal.value, signal.unit)}</td>
                      <td className="font-mono whitespace-nowrap">{formatHumanUs(frame.timestampUs, useLocalTimezone)}</td>
                    </tr>
                  )),
                )}
              </tbody>
            </Table>
          </Card>
        </section>
      )}

      <section className="space-y-2">
        <h4 className={sectionHeaderText}>{t("udsView.exchanges")}</h4>
        <Card padding="none" className="overflow-hidden">
          <Table>
            <thead>
              <tr>
                <th>{t("udsView.time")}</th>
                <th>{t("udsView.ids")}</th>
                <th>{t("udsView.service")}</th>
                <th>{t("udsView.outcome")}</th>
                <th>{t("udsView.decoded")}</th>
                <th>{t("udsView.response")}</th>
                <th className="text-right">{t("udsView.latency")}</th>
              </tr>
            </thead>
            <tbody>
              {/* The store appends in place, so the array's identity never changes. */}
              {messages
                .slice()
                .reverse()
                .map((m, i) => {
                  const id = (n: number) => formatProtocolFrameId("can", n, displayFrameIdFormat, m.isExtended);
                  const outcome = m.exchange?.transaction.outcome;
                  const answer = outcome?.kind === "answered" || outcome?.kind === "malformed" ? outcome : null;
                  const response = answer?.response ?? m.unsolicited;
                  const decoded = m.records
                    .flatMap((r) => r.signals.map((s) => `${s.name} ${withUnit(s.display, s.unit)}`))
                    .join(", ");
                  return (
                    <tr key={`${m.timestampUs}-${m.channel}-${i}`}>
                      <td className="font-mono whitespace-nowrap">{formatHumanUs(m.timestampUs, useLocalTimezone)}</td>
                      <td className="font-mono whitespace-nowrap">{`${id(m.requestId)} → ${id(m.peerId)}`}</td>
                      <td>{m.exchange ? m.exchange.name || t("udsView.unnamed") : t("udsView.unsolicited")}</td>
                      <td>{m.exchange && <UdsOutcome exchange={m.exchange} />}</td>
                      <td className="font-mono">{decoded}</td>
                      <td className="font-mono truncate max-w-56" title={response ? spacedHex(response) : undefined}>
                        {response && spacedHex(response)}
                      </td>
                      <td className="text-right">{answer && formatDeltaUs(answer.latencyUs)}</td>
                    </tr>
                  );
                })}
            </tbody>
          </Table>
        </Card>
      </section>
    </div>
  );
}
