import { create } from "zustand";

type DetectedBannerState = { dismissed: boolean; dismiss: () => void };

// Outlives the library screen, so a dismissed banner stays hidden until the app restarts.
export const useDetectedBanner = create<DetectedBannerState>()((set) => ({
  dismissed: false,
  dismiss: () => set({ dismissed: true }),
}));
