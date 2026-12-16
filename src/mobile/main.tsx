import React from "react";
import ReactDOM from "react-dom/client";
import "@/index.css";
import { MobileApp } from "@/mobile/MobileApp";

if ("serviceWorker" in navigator) {
  window.addEventListener("load", () => {
    void navigator.serviceWorker.register("/sw.js").catch(() => {});
  });
}

ReactDOM.createRoot(document.getElementById("root")!).render(
  <React.StrictMode>
    <MobileApp />
  </React.StrictMode>
);
