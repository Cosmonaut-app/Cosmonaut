import { Loader2 } from "lucide-react";
import { useEffect, useState } from "react";
import { toast } from "sonner";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { Label } from "@/components/ui/label";
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from "@/components/ui/select";
import { useAsyncAction } from "@/hooks/useAsyncAction";
import * as commands from "@/lib/commands";
import { formatError } from "@/lib/errors";
import type { AzureCliCosmosAccount, ConnectionInfo } from "@/lib/types";
import { useConnectionStore } from "@/stores/connectionStore";

/**
 * How the form collects credentials.
 *
 * - `key`: the user pastes an account key.
 * - `azureCli`: the account key is fetched with `az` for a discovered account.
 * - `entraId`: no key at all; the backend authenticates with the signed-in
 *   Azure identity and the account's RBAC role assignments.
 */
type CredentialSource = "key" | "azureCli" | "entraId";

/**
 * Defaults for the local Cosmos DB emulator.
 *
 * The key is Microsoft's published well-known emulator key — identical on every
 * install, so it is not a secret. The backend recognises emulator hosts and
 * relaxes TLS validation for them only (see `src-tauri/src/emulator.rs`).
 */
const EMULATOR_ENDPOINT = "https://localhost:8081/";
const EMULATOR_KEY =
  "C2y6yDjf5/R+ob0N8A7Cgv30VRDJIWEHLM+4QDU5DE2nQ9nDuVTqobD4b8mGGyPMbIZnqyMsEcaGQy67XIw/Jw==";

interface ConnectionFormProps {
  connection?: ConnectionInfo;
  onDone: (result: "saved" | "cancelled") => void;
}

export function ConnectionForm({ connection, onDone }: ConnectionFormProps) {
  // Where credentials come from, which is not the same as how the backend
  // authenticates: both "key" and "azureCli" end up signing with an account
  // key, while "entraId" carries no key at all and uses RBAC.
  const [credentialSource, setCredentialSource] = useState<CredentialSource>(
    connection?.auth_mode === "entra_id" ? "entraId" : "key",
  );
  const [name, setName] = useState(connection?.name ?? "");
  const [endpoint, setEndpoint] = useState(connection?.endpoint ?? "");
  const [key, setKey] = useState("");
  const [resourceGroup, setResourceGroup] = useState("");
  const [accountName, setAccountName] = useState("");
  const [subscriptionId, setSubscriptionId] = useState("");
  const [useSecondaryKey, setUseSecondaryKey] = useState(false);
  const [decryptionKeyId, setDecryptionKeyId] = useState(
    connection?.decryption_profile?.key_vault_key_id ?? "",
  );
  const [azureAccounts, setAzureAccounts] = useState<AzureCliCosmosAccount[]>([]);
  const [selectedAzureAccountId, setSelectedAzureAccountId] = useState<string>("");
  const [azureAccountsError, setAzureAccountsError] = useState<string | null>(null);

  const { saveConnection, saveConnectionViaAzureCli } = useConnectionStore();

  const loadAccountsAction = useAsyncAction(async () => {
    setAzureAccountsError(null);
    try {
      const accounts = await commands.listCosmosAccountsViaAzureCli();
      setAzureAccounts(accounts);
      if (accounts.length === 0) {
        setAzureAccountsError("No Cosmos DB accounts found for current Azure CLI context.");
      }
      return accounts;
    } catch (err) {
      // Reported inline next to the account picker rather than as a toast, so the
      // user can see it while correcting the form.
      setAzureAccounts([]);
      setAzureAccountsError(formatError(err));
      return [];
    }
  });

  const loadAzureAccounts = loadAccountsAction.run;

  // Entra ID uses the same account picker as the CLI key lookup: the user is
  // signed in either way, and picking a discovered account records the Azure
  // resource metadata that metrics and the RBAC error hint rely on.
  const usesAzureAccountPicker = credentialSource !== "key";

  useEffect(() => {
    if (usesAzureAccountPicker) {
      loadAzureAccounts();
    }
  }, [usesAzureAccountPicker, loadAzureAccounts]);

  useEffect(() => {
    if (!connection) {
      return;
    }

    const detectAzureConnection = async () => {
      try {
        const accounts = await commands.listCosmosAccountsViaAzureCli();
        setAzureAccounts(accounts);

        const normalize = (value: string) => value.trim().replace(/\/+$/, "").toLowerCase();
        const match = accounts.find(
          (a) => normalize(a.endpoint) === normalize(connection.endpoint),
        );

        if (!match) {
          return;
        }

        // An Entra ID connection already knows how it authenticates; only
        // fill in the discovered account details.
        if (connection.auth_mode !== "entra_id") {
          setCredentialSource("azureCli");
        }
        setSelectedAzureAccountId(match.id);
        setResourceGroup(match.resourceGroup);
        setAccountName(match.name);
        setSubscriptionId(match.subscriptionId ?? "");
      } catch {
        // Keep existing mode and inputs if Azure CLI lookup is unavailable.
      }
    };

    detectAzureConnection();
  }, [connection]);

  useEffect(() => {
    if (!selectedAzureAccountId) {
      return;
    }
    const selected = azureAccounts.find((a) => a.id === selectedAzureAccountId);
    if (!selected) {
      return;
    }
    if (!name.trim()) {
      setName(selected.name);
    }
    setEndpoint(selected.endpoint);
    setResourceGroup(selected.resourceGroup);
    setAccountName(selected.name);
    setSubscriptionId(selected.subscriptionId ?? "");
  }, [selectedAzureAccountId, azureAccounts, name]);

  const handleSubmit = async (e: React.FormEvent) => {
    e.preventDefault();

    if (!name.trim() || !endpoint.trim()) {
      toast.error("Name and endpoint are required");
      return;
    }

    if (credentialSource === "key" && !connection && !key.trim()) {
      toast.error("Account key is required");
      return;
    }

    void saveAction.run();
  };

  const saveAction = useAsyncAction(
    async () => {
      const decryptionProfile = decryptionKeyId.trim()
        ? ({
            auth_method: "azureCli",
            key_vault_key_id: decryptionKeyId.trim(),
          } as const)
        : null;

      if (credentialSource === "key") {
        await saveConnection(
          name.trim(),
          endpoint.trim(),
          key.trim(),
          "key",
          decryptionProfile,
          connection?.id,
        );
      } else {
        await saveConnectionViaAzureCli({
          name: name.trim(),
          endpoint: endpoint.trim(),
          resourceGroup: resourceGroup.trim(),
          accountName: accountName.trim(),
          subscriptionId: subscriptionId.trim() || undefined,
          // Under Entra ID no key is fetched, so the primary/secondary choice
          // is meaningless.
          useSecondaryKey: credentialSource === "entraId" ? false : useSecondaryKey,
          authMode: credentialSource === "entraId" ? "entra_id" : "key",
          decryptionProfile,
          id: connection?.id,
        });
      }
      setName("");
      setEndpoint("");
      setKey("");
      setResourceGroup("");
      setAccountName("");
      setSubscriptionId("");
      setUseSecondaryKey(false);
      setDecryptionKeyId("");
      onDone("saved");
      return true;
    },
    {
      errorMessage: "Failed to save",
      successMessage: connection ? "Connection updated" : "Connection saved",
    },
  );

  return (
    <form onSubmit={handleSubmit} className="space-y-3">
      <div className="space-y-1.5">
        <Label htmlFor="conn-name">Name</Label>
        <Input
          id="conn-name"
          placeholder="My Cosmos DB"
          value={name}
          onChange={(e) => setName(e.target.value)}
        />
      </div>
      <div className="space-y-1.5">
        <Label htmlFor="conn-auth-mode">Authentication</Label>
        <Select
          value={credentialSource}
          onValueChange={(value) => setCredentialSource(value as CredentialSource)}
        >
          <SelectTrigger id="conn-auth-mode" className="w-full">
            <SelectValue />
          </SelectTrigger>
          <SelectContent>
            <SelectItem value="key">Account Key</SelectItem>
            <SelectItem value="azureCli">Azure CLI Login (az)</SelectItem>
            <SelectItem value="entraId">Microsoft Entra ID (RBAC)</SelectItem>
          </SelectContent>
        </Select>
        {credentialSource === "entraId" && (
          <p className="text-xs text-muted-foreground">
            Uses your <code>az login</code> identity — no account key is stored. Requires a Cosmos
            DB data-plane role assignment on the account; control-plane roles such as Owner are not
            enough.
          </p>
        )}
      </div>
      <div className="space-y-1.5">
        <div className="flex items-center justify-between gap-2">
          <Label htmlFor="conn-endpoint">Endpoint URL</Label>
          {credentialSource === "key" && (
            <Button
              type="button"
              variant="ghost"
              className="h-7 px-2 text-xs"
              onClick={() => {
                setEndpoint(EMULATOR_ENDPOINT);
                setKey(EMULATOR_KEY);
                if (!name) setName("Local Emulator");
              }}
            >
              Use emulator
            </Button>
          )}
        </div>
        <Input
          id="conn-endpoint"
          placeholder="https://myaccount.documents.azure.com:443/"
          value={endpoint}
          onChange={(e) => setEndpoint(e.target.value)}
        />
      </div>
      {credentialSource === "key" ? (
        <div className="space-y-1.5">
          <Label htmlFor="conn-key">
            {connection ? "Account Key (optional for edit)" : "Account Key"}
          </Label>
          <Input
            id="conn-key"
            type="password"
            placeholder={connection ? "Leave empty to keep existing key" : "Enter your account key"}
            value={key}
            onChange={(e) => setKey(e.target.value)}
          />
        </div>
      ) : (
        <>
          <div className="space-y-1.5">
            <div className="flex items-center justify-between gap-2">
              <Label htmlFor="conn-azure-account">Detected Cosmos Account</Label>
              <Button
                type="button"
                variant="ghost"
                className="h-7 px-2 text-xs"
                onClick={loadAzureAccounts}
                disabled={loadAccountsAction.isPending}
              >
                {loadAccountsAction.isPending ? (
                  <>
                    <Loader2 className="mr-1 h-3 w-3 animate-spin" />
                    Refreshing
                  </>
                ) : (
                  "Refresh"
                )}
              </Button>
            </div>
            <Select
              value={selectedAzureAccountId}
              onValueChange={setSelectedAzureAccountId}
              disabled={loadAccountsAction.isPending || azureAccounts.length === 0}
            >
              <SelectTrigger id="conn-azure-account" className="w-full">
                <SelectValue
                  placeholder={
                    loadAccountsAction.isPending
                      ? "Loading accounts..."
                      : "Select account (auto-fill fields)"
                  }
                />
              </SelectTrigger>
              <SelectContent>
                {azureAccounts.map((account) => (
                  <SelectItem key={account.id} value={account.id}>
                    {account.name} ({account.resourceGroup})
                  </SelectItem>
                ))}
              </SelectContent>
            </Select>
            {azureAccountsError && (
              <p className="text-xs text-muted-foreground">{azureAccountsError}</p>
            )}
          </div>
          <div className="space-y-1.5">
            <Label htmlFor="conn-rg">Azure Resource Group</Label>
            <Input
              id="conn-rg"
              placeholder="my-resource-group (optional if auto-detected)"
              value={resourceGroup}
              onChange={(e) => setResourceGroup(e.target.value)}
            />
          </div>
          <div className="space-y-1.5">
            <Label htmlFor="conn-account">Cosmos Account Name</Label>
            <Input
              id="conn-account"
              placeholder="my-cosmos-account (optional if auto-detected)"
              value={accountName}
              onChange={(e) => setAccountName(e.target.value)}
            />
          </div>
          <div className="space-y-1.5">
            <Label htmlFor="conn-subscription">Subscription ID (optional)</Label>
            <Input
              id="conn-subscription"
              placeholder="00000000-0000-0000-0000-000000000000"
              value={subscriptionId}
              onChange={(e) => setSubscriptionId(e.target.value)}
            />
          </div>
          {credentialSource === "azureCli" && (
            <label className="flex items-center gap-2 text-sm text-muted-foreground">
              <input
                type="checkbox"
                checked={useSecondaryKey}
                onChange={(e) => setUseSecondaryKey(e.target.checked)}
              />
              Use secondary key instead of primary key
            </label>
          )}
        </>
      )}
      <div className="space-y-1.5 rounded-md border border-border/70 bg-muted/20 p-3">
        <div className="space-y-1">
          <Label htmlFor="conn-kv-key">Always Encrypted Key Vault Key</Label>
          <p className="text-xs leading-relaxed text-muted-foreground">
            Optional per-connection Key Vault key URI for Cosmos Always Encrypted. Cosmonaut uses
            Azure CLI to validate this key during connection tests and shows the decrypt state in
            the document viewer.
          </p>
        </div>
        <Input
          id="conn-kv-key"
          placeholder="https://my-vault.vault.azure.net/keys/my-key/<version>"
          value={decryptionKeyId}
          onChange={(e) => setDecryptionKeyId(e.target.value)}
          spellCheck={false}
          autoCapitalize="none"
          autoCorrect="off"
        />
        <p className="text-[11px] text-muted-foreground">
          Azure CLI login is used for Key Vault access. The current Rust backend still reads
          encrypted documents as ciphertext.
        </p>
      </div>
      <div className="flex gap-2 pt-2">
        <Button type="submit" disabled={saveAction.isPending}>
          {saveAction.isPending && <Loader2 className="mr-2 h-4 w-4 animate-spin" />}
          {connection ? "Update" : "Add Connection"}
        </Button>
        {connection && (
          <Button type="button" variant="ghost" onClick={() => onDone("cancelled")}>
            Cancel
          </Button>
        )}
      </div>
    </form>
  );
}
