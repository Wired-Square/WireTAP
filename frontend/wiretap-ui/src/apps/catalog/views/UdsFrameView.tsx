// ui/src/apps/catalog/views/UdsFrameView.tsx

import { useTranslation } from "react-i18next";
import { spacedHex, byteToHex } from "../../../utils/byteUtils";
import FrameSignalsSection, { type FrameSignalsSectionProps } from "./FrameSignalsSection";
import { NotesCard, PropertyCard } from "./PropertyCard";

export type UdsFrameViewProps = FrameSignalsSectionProps;

export default function UdsFrameView(props: UdsFrameViewProps) {
  const { t } = useTranslation("catalog");
  const frame = props.selectedNode.metadata!.frame!;
  const none = <span className="text-muted">{t("canFrameView.none")}</span>;
  const sessions = frame.udsSessions ?? [];

  return (
    <div className="space-y-6">
      <div className="grid grid-cols-2 gap-4">
        <PropertyCard label={t("udsFrame.request")}>{spacedHex(frame.udsRequest ?? [])}</PropertyCard>
        <PropertyCard label={t("udsFrame.side")}>{t(`udsFrame.sides.${frame.udsSide ?? "response"}`)}</PropertyCard>
        <PropertyCard label={t("udsFrame.name")}>{frame.name ?? none}</PropertyCard>
        <PropertyCard label={t("udsFrame.node")}>{frame.udsNode ?? t("udsFrame.everyEcu")}</PropertyCard>
        <PropertyCard label={t("udsFrame.length")}>{frame.length ? t("udsFrame.lengthBytes", { count: frame.length }) : none}</PropertyCard>
        <PropertyCard label={t("udsFrame.response")}>{frame.udsResponse ? spacedHex(frame.udsResponse) : none}</PropertyCard>
        <PropertyCard label={t("udsFrame.sessions")}>{sessions.length ? spacedHex(sessions) : none}</PropertyCard>
        <PropertyCard label={t("udsFrame.security")}>{frame.udsSecurity == null ? none : byteToHex(frame.udsSecurity)}</PropertyCard>
      </div>

      <NotesCard notes={frame.notes} />

      <FrameSignalsSection {...props} />
    </div>
  );
}
