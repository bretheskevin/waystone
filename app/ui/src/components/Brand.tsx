import { cn } from "@/lib/utils";

export function Brand({ className }: { className?: string }) {
  return (
    <div className={cn("flex items-center gap-3", className)}>
      <svg width="22" height="22" viewBox="0 0 24 24" aria-hidden="true">
        <path d="M12 2 21 7v10l-9 5-9-5V7z" fill="var(--primary)" />
        <path d="M12 7v10" stroke="var(--background)" strokeWidth="2" />
      </svg>
      <span className="text-brand font-semibold">Waystone</span>
    </div>
  );
}
