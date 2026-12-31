import { useQuery } from "@tanstack/react-query";
import { useState } from "react";
import { api } from "@/lib/api";
import { loggedFetch } from "@/lib/logged";
import { keys } from "@/lib/queries";
import type { LichiiProfile } from "@/lib/types";

const LICHII = "lichii";

const lichiiProfiles = (path: string) =>
  loggedFetch("lichii profiles", () => api.lichiiProfiles(path), (profiles) => `${profiles.length} found`);

// The Lichii profile a source sends: none (the first one) unless the folder holds several, then
// the `wanted` one if listed, else the first. Unread profiles keep the `stored` choice.
function profileToSend(profiles: LichiiProfile[] | undefined, wanted: string | null, stored: string | null): string | null {
  if (!profiles) return stored;
  if (profiles.length <= 1) return null;
  return (profiles.find((p) => p.id === wanted) ?? profiles[0]).id;
}

type LichiiProfileChoice = {
  // What the source sends: null for the first profile, or for another adapter.
  profile: string | null;
  // The profile select's options: empty unless the folder holds several profiles.
  options: { value: string; label: string }[];
  choose: (id: string) => void;
  // The folder's profiles are being read: `profile` may still be the previous folder's choice.
  loading: boolean;
};

// The Lichii profile of a source on `folder`, read once the folder is `ready`; `stored` is the
// edited source's own choice.
export function useLichiiProfile(adapter: string, folder: string, ready: boolean, stored: string | null): LichiiProfileChoice {
  // null until the user picks a profile.
  const [chosen, setChosen] = useState<string | null>(null);
  const isLichii = adapter === LICHII;
  const profiles = useQuery({
    queryKey: keys.lichiiProfiles(folder),
    queryFn: () => lichiiProfiles(folder),
    enabled: isLichii && ready && folder !== "",
    staleTime: 0,
  });
  if (!isLichii) return { profile: null, options: [], choose: setChosen, loading: false };
  const list = profiles.data ?? [];
  return {
    profile: profileToSend(profiles.data, chosen ?? stored, stored),
    options: list.length > 1 ? list.map((p) => ({ value: p.id, label: p.name })) : [],
    choose: setChosen,
    loading: profiles.isFetching,
  };
}
