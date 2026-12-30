// ui/src/components/icons.tsx

import type { ReactNode, RefAttributes, SVGProps } from "react";
import {
  VIEW_BOX,
  alert,
  archive,
  arrowDown,
  arrowDownLine,
  arrowLeft,
  arrowRight,
  arrowUp,
  arrowUpCircle,
  bang,
  barChart,
  battery,
  batteryBang,
  batteryCharging,
  batteryFull,
  batteryLow,
  bell,
  bellStruck,
  binary,
  bolt,
  boltStruck,
  book,
  bookmark,
  boxIn,
  branch,
  broadcast,
  bulb,
  bulbStruck,
  bus,
  bust,
  bustMinus,
  bustPlus,
  busts,
  cable,
  calculator,
  car,
  carFront,
  check,
  checkCircle,
  checkDouble,
  checkSquare,
  chevronDown,
  chevronLeft,
  chevronRight,
  chevronsLeft,
  chevronsRight,
  chevronsUp,
  chevronUp,
  chip,
  circle,
  clipboardCopy,
  clipboardList,
  clipboardPaste,
  clock,
  cloudDownload,
  cloudRain,
  cloudUpload,
  cog,
  compare,
  connector,
  copy,
  copyPlus,
  crosshair,
  dashedCircle,
  database,
  databaseBolt,
  divide,
  doorClosed,
  doorOpen,
  dotCircle,
  download,
  drive,
  driveDownload,
  driveUpload,
  droplet,
  droplets,
  exit,
  expand,
  eye,
  eyeStruck,
  fan,
  fastForward,
  flag,
  flame,
  flask,
  floppy,
  fold,
  folderBranch,
  folderOpen,
  fuelPump,
  funnel,
  gauge,
  glasses,
  globe,
  grid,
  grip,
  hash,
  history,
  info,
  key,
  landscape,
  layers,
  layout,
  lifebuoy,
  lineChart,
  link,
  list,
  listCheck,
  listFilter,
  listNumbered,
  listPlus,
  listX,
  lock,
  magnifier,
  magnifierFrame,
  mapMarker,
  merge,
  minus,
  monitor,
  moon,
  more,
  network,
  page,
  pageCode,
  pageDiff,
  pageDown,
  pagePlus,
  pageUp,
  pageX,
  palette,
  pause,
  pencil,
  penNib,
  pin,
  pinStruck,
  play,
  playCircle,
  plug,
  plus,
  power,
  powerStruck,
  pullRequest,
  pulse,
  questionCircle,
  radar,
  redo,
  refresh,
  remoteAccount,
  rewind,
  robot,
  ruler,
  send,
  server,
  shapes,
  shield,
  shieldBang,
  shieldCheck,
  shortRange,
  shuffle,
  sidebar,
  sidebarClose,
  signal,
  skipBack,
  skipForward,
  slashSquare,
  sliders,
  snowflake,
  sparkles,
  speaker,
  speakerX,
  spinner,
  star,
  stethoscope,
  stop,
  stopCircle,
  sun,
  swap,
  swapVertical,
  target,
  terminal,
  text,
  textSelect,
  thermometer,
  thermometerCold,
  thermometerHot,
  tiles,
  toggleOff,
  toggleOn,
  trash,
  undo,
  unfold,
  unlink,
  unlock,
  unplug,
  upload,
  wand,
  waves,
  wind,
  window,
  wireless,
  wirelessStruck,
  workflow,
  wrench,
  x,
  xCircle,
} from "@wired-square/icons/bodies";

type GlyphProps = Omit<SVGProps<SVGSVGElement>, "ref" | "children" | "dangerouslySetInnerHTML"> &
  RefAttributes<SVGSVGElement> & { size?: number | string };

export type Glyph = (props: GlyphProps) => ReactNode;

const isLabelled = (props: object) =>
  Object.keys(props).some((name) => name.startsWith("aria-") || name === "role" || name === "title");

const drawn = new Map<string, Glyph>();

/** One component per drawing, so two names for the same picture compare equal. */
function glyph(body: string): Glyph {
  const known = drawn.get(body);
  if (known) return known;
  const markup = { __html: body };
  const Drawn: Glyph = ({ size = 24, strokeWidth = 2, ...rest }) => (
    <svg
      viewBox={VIEW_BOX}
      width={size}
      height={size}
      fill="none"
      stroke="currentColor"
      strokeWidth={strokeWidth}
      strokeLinecap="round"
      strokeLinejoin="round"
      aria-hidden={isLabelled(rest) ? undefined : true}
      {...rest}
      dangerouslySetInnerHTML={markup}
    />
  );
  drawn.set(body, Drawn);
  return Drawn;
}

export const Activity = glyph(pulse);
export const AlertCircle = glyph(bang);
export const AlertTriangle = glyph(alert);
export const AppWindow = glyph(window);
export const Archive = glyph(archive);
export const ArrowDown = glyph(arrowDown);
export const ArrowDownToLine = glyph(arrowDownLine);
export const ArrowLeft = glyph(arrowLeft);
export const ArrowLeftRight = glyph(swap);
export const ArrowRight = glyph(arrowRight);
export const ArrowRightLeft = glyph(swap);
export const ArrowUp = glyph(arrowUp);
export const ArrowUpCircle = glyph(arrowUpCircle);
export const ArrowUpDown = glyph(swapVertical);
export const BarChart2 = glyph(barChart);
export const BarChart3 = glyph(barChart);
export const Battery = glyph(battery);
export const BatteryCharging = glyph(batteryCharging);
export const BatteryFull = glyph(batteryFull);
export const BatteryLow = glyph(batteryLow);
export const BatteryWarning = glyph(batteryBang);
export const Bell = glyph(bell);
export const BellOff = glyph(bellStruck);
export const Binary = glyph(binary);
export const Bluetooth = glyph(shortRange);
export const Bookmark = glyph(bookmark);
export const BookOpen = glyph(book);
export const Bot = glyph(robot);
export const Bus = glyph(bus);
export const Cable = glyph(cable);
export const Calculator = glyph(calculator);
export const Car = glyph(car);
export const CarFront = glyph(carFront);
export const Check = glyph(check);
export const CheckCheck = glyph(checkDouble);
export const CheckCircle = glyph(checkCircle);
export const CheckCircle2 = glyph(checkCircle);
export const CheckSquare = glyph(checkSquare);
export const ChevronDown = glyph(chevronDown);
export const ChevronLeft = glyph(chevronLeft);
export const ChevronRight = glyph(chevronRight);
export const ChevronsLeft = glyph(chevronsLeft);
export const ChevronsRight = glyph(chevronsRight);
export const ChevronsUp = glyph(chevronsUp);
export const ChevronUp = glyph(chevronUp);
export const Circle = glyph(circle);
export const CircleCheck = glyph(checkCircle);
export const CircleDashed = glyph(dashedCircle);
export const CircleDot = glyph(dotCircle);
export const CircleX = glyph(xCircle);
export const ClipboardCopy = glyph(clipboardCopy);
export const ClipboardList = glyph(clipboardList);
export const ClipboardPaste = glyph(clipboardPaste);
export const Clock = glyph(clock);
export const CloudDownload = glyph(cloudDownload);
export const CloudRain = glyph(cloudRain);
export const CloudUpload = glyph(cloudUpload);
export const Cog = glyph(cog);
export const Copy = glyph(copy);
export const CopyPlus = glyph(copyPlus);
export const Cpu = glyph(chip);
export const Crosshair = glyph(crosshair);
export const Database = glyph(database);
export const DatabaseZap = glyph(databaseBolt);
export const Divide = glyph(divide);
export const DoorClosed = glyph(doorClosed);
export const DoorOpen = glyph(doorOpen);
export const Download = glyph(download);
export const Droplet = glyph(droplet);
export const Droplets = glyph(droplets);
export const Edit2 = glyph(pencil);
export const EllipsisVertical = glyph(more);
export const Eye = glyph(eye);
export const EyeOff = glyph(eyeStruck);
export const Fan = glyph(fan);
export const FastForward = glyph(fastForward);
export const FileCode = glyph(pageCode);
export const FileDiff = glyph(pageDiff);
export const FileDown = glyph(pageDown);
export const FilePlus = glyph(pagePlus);
export const FileText = glyph(page);
export const FileUp = glyph(pageUp);
export const FileX = glyph(pageX);
export const Filter = glyph(funnel);
export const Flag = glyph(flag);
export const Flame = glyph(flame);
export const FlaskConical = glyph(flask);
export const FolderGit2 = glyph(folderBranch);
export const FolderOpen = glyph(folderOpen);
export const FoldVertical = glyph(fold);
export const Fuel = glyph(fuelPump);
export const Gauge = glyph(gauge);
export const GitBranch = glyph(branch);
export const GitCompare = glyph(compare);
export const Github = glyph(remoteAccount);
export const GitMerge = glyph(merge);
export const GitPullRequestArrow = glyph(pullRequest);
export const Glasses = glyph(glasses);
export const Globe = glyph(globe);
export const Grid3X3 = glyph(grid);
export const GripVertical = glyph(grip);
export const HardDrive = glyph(drive);
export const HardDriveDownload = glyph(driveDownload);
export const HardDriveUpload = glyph(driveUpload);
export const Hash = glyph(hash);
export const HelpCircle = glyph(questionCircle);
export const History = glyph(history);
export const Image = glyph(landscape);
export const Import = glyph(boxIn);
export const Info = glyph(info);
export const KeyRound = glyph(key);
export const Layers = glyph(layers);
export const Layout = glyph(layout);
export const LayoutGrid = glyph(tiles);
export const LifeBuoy = glyph(lifebuoy);
export const Lightbulb = glyph(bulb);
export const LightbulbOff = glyph(bulbStruck);
export const LineChart = glyph(lineChart);
export const Link = glyph(link);
export const Link2 = glyph(link);
export const List = glyph(list);
export const ListChecks = glyph(listCheck);
export const ListFilter = glyph(listFilter);
export const ListOrdered = glyph(listNumbered);
export const ListPlus = glyph(listPlus);
export const ListX = glyph(listX);
export const Loader = glyph(spinner);
export const Loader2 = glyph(spinner);
export const LoaderCircle = glyph(spinner);
export const Lock = glyph(lock);
export const LogOut = glyph(exit);
export const MapPin = glyph(mapMarker);
export const Maximize2 = glyph(expand);
export const Minus = glyph(minus);
export const Monitor = glyph(monitor);
export const Moon = glyph(moon);
export const Network = glyph(network);
export const Palette = glyph(palette);
export const PanelLeft = glyph(sidebar);
export const PanelLeftClose = glyph(sidebarClose);
export const Pause = glyph(pause);
export const Pencil = glyph(pencil);
export const PenTool = glyph(penNib);
export const Pin = glyph(pin);
export const PinOff = glyph(pinStruck);
export const Play = glyph(play);
export const PlayCircle = glyph(playCircle);
export const Plug = glyph(plug);
export const Plus = glyph(plus);
export const Power = glyph(power);
export const PowerOff = glyph(powerStruck);
export const Radar = glyph(radar);
export const Radio = glyph(broadcast);
export const RefreshCcw = glyph(refresh);
export const RefreshCw = glyph(refresh);
export const Rewind = glyph(rewind);
export const RotateCcw = glyph(undo);
export const RotateCw = glyph(redo);
export const Ruler = glyph(ruler);
export const Save = glyph(floppy);
export const ScanSearch = glyph(magnifierFrame);
export const Search = glyph(magnifier);
export const Send = glyph(send);
export const Server = glyph(server);
export const Settings = glyph(cog);
export const Settings2 = glyph(sliders);
export const Shapes = glyph(shapes);
export const Shield = glyph(shield);
export const ShieldAlert = glyph(shieldBang);
export const ShieldCheck = glyph(shieldCheck);
export const Shuffle = glyph(shuffle);
export const Signal = glyph(signal);
export const SkipBack = glyph(skipBack);
export const SkipForward = glyph(skipForward);
export const SlidersHorizontal = glyph(sliders);
export const Snowflake = glyph(snowflake);
export const Sparkles = glyph(sparkles);
export const Square = glyph(stop);
export const SquareSlash = glyph(slashSquare);
export const Star = glyph(star);
export const Stethoscope = glyph(stethoscope);
export const StopCircle = glyph(stopCircle);
export const Sun = glyph(sun);
export const Target = glyph(target);
export const Terminal = glyph(terminal);
export const TextSelect = glyph(textSelect);
export const Thermometer = glyph(thermometer);
export const ThermometerSnowflake = glyph(thermometerCold);
export const ThermometerSun = glyph(thermometerHot);
export const ToggleLeft = glyph(toggleOff);
export const ToggleRight = glyph(toggleOn);
export const Trash2 = glyph(trash);
export const TriangleAlert = glyph(alert);
export const Type = glyph(text);
export const Undo2 = glyph(undo);
export const UnfoldVertical = glyph(unfold);
export const Unlink = glyph(unlink);
export const Unlock = glyph(unlock);
export const Unplug = glyph(unplug);
export const Upload = glyph(upload);
export const UploadCloud = glyph(cloudUpload);
export const Usb = glyph(connector);
export const User = glyph(bust);
export const UserMinus = glyph(bustMinus);
export const UserPlus = glyph(bustPlus);
export const Users = glyph(busts);
export const Volume2 = glyph(speaker);
export const VolumeX = glyph(speakerX);
export const Wand2 = glyph(wand);
export const Waves = glyph(waves);
export const Wifi = glyph(wireless);
export const WifiOff = glyph(wirelessStruck);
export const Wind = glyph(wind);
export const Workflow = glyph(workflow);
export const Wrench = glyph(wrench);
export const X = glyph(x);
export const XCircle = glyph(xCircle);
export const Zap = glyph(bolt);
export const ZapOff = glyph(boltStruck);
