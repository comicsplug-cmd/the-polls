import { ImageResponse } from "next/og";

export const alt = "The Polls — independent Nigerian mock polls, not INEC";
export const size = { width: 1200, height: 630 };
export const contentType = "image/png";

export default function OpengraphImage() {
  return new ImageResponse(
    <div
      style={{
        width: "100%",
        height: "100%",
        display: "flex",
        flexDirection: "column",
        justifyContent: "space-between",
        background: "#f3f0e8",
        color: "#20322a",
        padding: "64px 72px",
      }}
    >
      <div style={{ display: "flex", alignItems: "center", gap: 18, fontSize: 26, letterSpacing: 5, fontFamily: "monospace" }}>
        <div
          style={{
            width: 52,
            height: 52,
            display: "flex",
            alignItems: "center",
            justifyContent: "center",
            border: "2px solid #2f5d46",
            borderRadius: 999,
            fontSize: 30,
            letterSpacing: 0,
          }}
        >
          P
        </div>
        <div style={{ display: "flex" }}>THE POLLS</div>
      </div>
      <div style={{ display: "flex", flexDirection: "column", gap: 18 }}>
        <div style={{ display: "flex", fontSize: 78, lineHeight: 1.04, letterSpacing: -2 }}>Cast your ballot.</div>
        <div style={{ display: "flex", fontSize: 78, lineHeight: 1.04, letterSpacing: -2 }}>Follow the count.</div>
        <div style={{ display: "flex", marginTop: 12, fontSize: 28, color: "#6b5a45" }}>Independent Nigerian mock polls. Not INEC.</div>
      </div>
      <div style={{ display: "flex", justifyContent: "space-between", fontSize: 21, letterSpacing: 3, color: "#7d5327", fontFamily: "monospace" }}>
        <div style={{ display: "flex" }}>2027 · NIGERIA</div>
        <div style={{ display: "flex" }}>CIVIC RECORD / 001</div>
      </div>
    </div>,
    { ...size },
  );
}
