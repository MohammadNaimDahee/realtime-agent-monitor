import { StrictMode } from "react";
import { createRoot } from "react-dom/client";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { App } from "./App";
import { useSignedOut } from "./auth";
import { SignedOut } from "./components/SignedOut";
import { applyStoredTheme } from "./hooks";
import "./index.css";

applyStoredTheme();

const qc = new QueryClient({
  defaultOptions: { queries: { staleTime: 30_000, refetchOnWindowFocus: false, retry: 1 } },
});

function Root() {
  const signedOut = useSignedOut();
  if (signedOut) return <SignedOut />;
  return (
    <QueryClientProvider client={qc}>
      <App />
    </QueryClientProvider>
  );
}

createRoot(document.getElementById("root")!).render(
  <StrictMode>
    <Root />
  </StrictMode>,
);
