export type CountdownProps = {
  openAt: string;
  closeAt: string;
  isOpen: boolean;
  serverNow: string;
  demoMode?: boolean;
};

export type CountdownState =
  | { kind: "demo" }
  | { kind: "checking" }
  | { kind: "open"; remainingMs: number; soon: boolean }
  | { kind: "waiting"; remainingMs: number }
  | { kind: "closed" };
