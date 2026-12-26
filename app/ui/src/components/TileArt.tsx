import { useGameArt } from "@/lib/queries";
import { systemShort } from "@/lib/systems";
import { initials, tileColor } from "@/lib/tiles";
import { cn } from "@/lib/utils";

type Props = {
  targetId: number;
  groupKey: string;
  name: string;
  system: string;
  size: "grid" | "wide" | "small";
  className?: string;
};

const TEXT = { grid: "text-initials", wide: "text-initials-lg", small: "text-base" } as const;

// Flat colour tile: the game's initials, the system bottom-left, and the
// cartridge icon on top when the backend can extract one (NDS).
export function TileArt({ targetId, groupKey, name, system, size, className }: Props) {
  const art = useGameArt(targetId, groupKey).data;
  return (
    <div
      aria-hidden="true"
      className={cn(
        "relative flex w-full items-center justify-center overflow-hidden rounded-lg",
        size === "wide" ? "aspect-video" : "aspect-square",
        size === "small" && "rounded-md",
        className,
      )}
      style={{ backgroundColor: tileColor(groupKey) }}
    >
      {art ? (
        <img
          src={art}
          alt=""
          className={cn("[image-rendering:pixelated]", size === "small" ? "size-8" : "size-1/2 max-h-[96px] max-w-[96px]")}
        />
      ) : (
        <span className={cn("font-semibold text-white/[0.92]", TEXT[size])}>{initials(name)}</span>
      )}
      {size !== "small" && (
        <span className="absolute bottom-2 left-3 text-micro font-medium text-white/80">{systemShort(system)}</span>
      )}
    </div>
  );
}
