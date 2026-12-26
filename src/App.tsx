import { ThemeProvider } from "next-themes";
import { ConnectionManager } from "@/components/connection/ConnectionManager";
import { AppLayout } from "@/components/layout/AppLayout";
import { Onboarding } from "@/components/onboarding/Onboarding";
import { Toaster } from "@/components/ui/sonner";
import { UpdatePrompt } from "@/components/update/UpdatePrompt";

function App() {
  return (
    <ThemeProvider attribute="class" defaultTheme="system" enableSystem>
      <AppLayout />
      <ConnectionManager />
      <Onboarding />
      <UpdatePrompt />
      <Toaster position="bottom-right" richColors />
    </ThemeProvider>
  );
}

export default App;
