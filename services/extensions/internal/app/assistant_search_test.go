package app

import (
	"os"
	"path/filepath"
	"strings"
	"testing"
)

func searchConfig(t *testing.T, search string) GoConfig {
	t.Helper()
	cfg, err := loadSearchConfig(t, search)
	if err != nil {
		t.Fatal(err)
	}
	return cfg
}

func loadSearchConfig(t *testing.T, search string) (GoConfig, error) {
	t.Helper()
	path := filepath.Join(t.TempDir(), "extensions.toml")
	text := "version=1\n[host]\ntoken_file='/tmp/host'\nmodules=['assistant']\n" +
		"[core]\nsocket='/tmp/core.sock'\nidentity_token_file='/tmp/identity'\nassistant_token_file='/tmp/assistant'\n" +
		"[assistant]\ndatabase_name='assistant_db'\ndatabase_url_file='/tmp/assistant-db'\ncursor_key_file='/tmp/cursor'\nagent_required=true\n" + search
	if err := os.WriteFile(path, []byte(text), 0600); err != nil {
		t.Fatal(err)
	}
	return LoadConfig(path)
}

func TestAssistantSearchConfigurationIsExplicitAndPrivate(t *testing.T) {
	const settings = "[assistant.search]\nprovider='exa'\napi_key_file='/tmp/exa-key'\ntimeout_ms=1250\n"
	cfg := searchConfig(t, settings)
	if cfg.Assistant.Search.Provider != "exa" || cfg.Assistant.Search.TimeoutMS != 1250 {
		t.Fatal("search configuration was not loaded")
	}
	for _, text := range []string{
		strings.Replace(settings, "provider='exa'", "provider='tavily'", 1),
		strings.Replace(settings, "provider='exa'", "provider='none'", 1),
		strings.Replace(settings, "api_key_file='/tmp/exa-key'", "api_key_file='relative'", 1),
		strings.Replace(settings, "api_key_file='/tmp/exa-key'", "api_key='do-not-put-secrets-in-config'", 1),
		strings.Replace(settings, "api_key_file", "APIKeyFile", 1),
		strings.Replace(settings, "timeout_ms=1250", "timeout_ms=30001", 1),
		strings.Replace(settings, "timeout_ms=1250", "timeout_ms=-1", 1),
	} {
		if _, err := loadSearchConfig(t, text); err == nil {
			t.Fatal("accepted invalid or ignored search configuration")
		}
	}
	cfg.Assistant.AgentRequired = false
	if validateAssistantConfiguration(cfg) == nil {
		t.Fatal("accepted search without the installed agent")
	}
	for _, text := range []string{"", "[assistant.search]\nprovider='none'\n"} {
		if err := validateAssistantSearchConfiguration(searchConfig(t, text)); err != nil {
			t.Fatal("disabled search configuration was rejected")
		}
	}
}
