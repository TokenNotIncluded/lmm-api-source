// Copyright (C) 2026 LIghtJUNction. SPDX-License-Identifier: AGPL-3.0-or-later.
package devrel

import (
	"bytes"
	"encoding/json"
	"fmt"
	"io"
	"net/http"
	"net/http/httptest"
	"net/url"
	"os"
	"path/filepath"
	"slices"
	"strconv"
	"strings"
	"testing"
)

type devrelProducerTransport func(*http.Request) (*http.Response, error)

func (transport devrelProducerTransport) RoundTrip(request *http.Request) (*http.Response, error) {
	return transport(request)
}

func producerContractRequest(t *testing.T, handler http.Handler, target string, expectedStatus int) []byte {
	t.Helper()
	recorder := httptest.NewRecorder()
	handler.ServeHTTP(recorder, httptest.NewRequest(http.MethodGet, target, nil))
	if recorder.Code != expectedStatus {
		t.Fatalf("GET %s returned %d, want %d: %s", target, recorder.Code, expectedStatus, recorder.Body.String())
	}
	if !strings.HasPrefix(recorder.Header().Get("Content-Type"), "application/json") {
		t.Fatalf("GET %s did not return JSON", target)
	}
	return recorder.Body.Bytes()
}

func producerContractSearch(t *testing.T, handler http.Handler, values url.Values) SearchResult {
	t.Helper()
	body := producerContractRequest(t, handler, "/search?"+values.Encode(), http.StatusOK)
	var result SearchResult
	if err := json.Unmarshal(body, &result); err != nil {
		t.Fatalf("decode producer search result: %v", err)
	}
	if result.Partial {
		t.Fatal("the three-bucket producer fixture unexpectedly returned a partial scan")
	}
	for _, record := range result.Users {
		if record.Meta.Status == "unavailable" {
			t.Fatalf("search exposed unavailable account %d", record.GitHub.ID)
		}
	}
	return result
}

func producerContractIDs(records []Record) []int64 {
	ids := make([]int64, len(records))
	for index, record := range records {
		ids[index] = record.GitHub.ID
	}
	return ids
}

// CI generates this directory with the pinned Node producer's fixture script.
// Reading its actual publication catches disagreements that Go-built fixtures
// cannot detect, including normalization, hash prefixes and bucket size.
func TestDevRelNodeProducerContract(t *testing.T) {
	fixtureDirectory := os.Getenv("DEVREL_FIXTURE_DIRECTORY")
	if fixtureDirectory == "" {
		t.Skip("set DEVREL_FIXTURE_DIRECTORY to the Node producer's published fixture")
	}
	root, err := filepath.Abs(fixtureDirectory)
	if err != nil {
		t.Fatal(err)
	}
	manifestBytes, err := os.ReadFile(filepath.Join(root, "manifest.json"))
	if err != nil {
		t.Fatalf("read Node publication manifest: %v", err)
	}
	var published Manifest
	if err := json.Unmarshal(manifestBytes, &published); err != nil {
		t.Fatalf("decode Node publication manifest: %v", err)
	}
	if published.Schema != 1 || published.BucketSize != 4096 || published.Generation == "" {
		t.Fatalf("unexpected producer contract: schema=%d bucket_size=%d generation=%q", published.Schema, published.BucketSize, published.Generation)
	}
	if len(published.Buckets) != 3 {
		t.Fatalf("expected three 4096-ID fixture buckets, got %d", len(published.Buckets))
	}
	wantCounts := Counts{Indexed: 6, Ready: 4, Pending: 1, Unavailable: 1}
	if published.Counts != wantCounts {
		t.Fatalf("producer counts = %+v, want %+v", published.Counts, wantCounts)
	}

	module, err := New("https://example.github.io/devrel/", "https://github.com/LIghtJUNction/devrel")
	if err != nil {
		t.Fatal(err)
	}
	module.client.Transport = devrelProducerTransport(func(request *http.Request) (*http.Response, error) {
		if request.Method != http.MethodGet || request.URL.Scheme != "https" ||
			request.URL.Host != "example.github.io" || !strings.HasPrefix(request.URL.Path, "/devrel/") ||
			request.URL.RawQuery != "" || request.URL.User != nil {
			t.Errorf("reader attempted a request outside the local producer fixture: %s", request.URL)
			return nil, fmt.Errorf("request outside producer fixture: %s", request.URL)
		}
		relative := strings.TrimPrefix(request.URL.Path, "/devrel/")
		if !filepath.IsLocal(relative) || strings.Contains(relative, "\\") {
			return nil, fmt.Errorf("invalid producer fixture path: %q", relative)
		}
		if relative != "manifest.json" && !strings.HasPrefix(relative, "snapshots/"+published.Generation+"/") {
			t.Errorf("reader requested a file outside the manifest's immutable snapshot: %s", relative)
			return nil, fmt.Errorf("unexpected snapshot path: %s", relative)
		}
		body, readErr := os.ReadFile(filepath.Join(root, filepath.FromSlash(relative)))
		status := http.StatusOK
		if os.IsNotExist(readErr) {
			status = http.StatusNotFound
			body = []byte(`{"error":"fixture file not found"}`)
		} else if readErr != nil {
			return nil, readErr
		}
		return &http.Response{
			StatusCode:    status,
			Header:        http.Header{"Content-Type": []string{"application/json"}},
			Body:          io.NopCloser(bytes.NewReader(body)),
			ContentLength: int64(len(body)),
			Request:       request,
		}, nil
	})
	handler := module.Handler()

	t.Run("manifest", func(t *testing.T) {
		var result Manifest
		if err := json.Unmarshal(producerContractRequest(t, handler, "/manifest", http.StatusOK), &result); err != nil {
			t.Fatal(err)
		}
		if result.Generation != published.Generation || result.BucketSize != 4096 || result.Counts != wantCounts {
			t.Fatalf("reader changed the producer manifest contract: %+v", result)
		}
	})

	queries := []struct {
		name   string
		values url.Values
		ids    []int64
	}{
		{"unicode source text", url.Values{"q": {"İΣΟΣ"}}, []int64{1}},
		{"unicode simple lowercase", url.Values{"q": {"iσοσ"}}, []int64{1}},
		{"Chinese across fields", url.Values{"q": {"上海"}}, []int64{1, 5000}},
		{"keywords AND", url.Values{"q": {"RUST 上海"}}, []int64{1, 5000}},
		{"Unicode whitespace", url.Values{"q": {"RUST\u0085上海"}}, []int64{1, 5000}},
		{"AND cannot combine different people", url.Values{"q": {"alice-rust python"}}, nil},
		{"AND across one person's fields", url.Values{"q": {"alice-rust Example"}}, []int64{1}},
		{"field substring filter", url.Values{"q": {"rust"}, "location": {"上海"}}, []int64{5000}},
		{"numeric bucket bounds", url.Values{"min_followers": {"100"}, "max_followers": {"100"}}, []int64{5000}},
		{"repository bounds", url.Values{"min_repos": {"10"}, "max_repos": {"10"}}, []int64{5000}},
		{"actual zero metrics", url.Values{"min_followers": {"0"}, "max_followers": {"0"}}, []int64{1, 10000}},
		{"pending account", url.Values{"profile": {"pending"}}, []int64{9000}},
		{"unknown is not zero", url.Values{"profile": {"pending"}, "max_followers": {"0"}}, nil},
		{"bot login", url.Values{"type": {"bot"}, "login": {"dependabot[bot]"}}, []int64{10000}},
		{"unavailable omitted", url.Values{"q": {"unavailable-person"}}, nil},
		{"no score order", url.Values{}, []int64{1, 2, 5000, 9000, 10000}},
	}
	for _, query := range queries {
		t.Run(query.name, func(t *testing.T) {
			result := producerContractSearch(t, handler, query.values)
			if got := producerContractIDs(result.Users); !slices.Equal(got, query.ids) {
				t.Fatalf("query %s returned IDs %v, want %v", query.values.Encode(), got, query.ids)
			}
			if result.Generation != published.Generation || result.Counts != wantCounts || result.HasMore {
				t.Fatalf("inconsistent small-fixture result: generation=%q counts=%+v has_more=%v", result.Generation, result.Counts, result.HasMore)
			}
		})
	}

	t.Run("stable ID pagination across 4096 buckets", func(t *testing.T) {
		values := url.Values{"limit": {"2"}}
		var collected []int64
		var after int64
		finished := false
		for page := 0; page < 4; page++ {
			result := producerContractSearch(t, handler, values)
			if result.Generation != published.Generation {
				t.Fatal("pagination changed generations")
			}
			for _, user := range result.Users {
				if user.GitHub.ID <= after {
					t.Fatalf("pagination repeated or reordered ID %d after %d", user.GitHub.ID, after)
				}
				after = user.GitHub.ID
				collected = append(collected, after)
			}
			if !result.HasMore {
				finished = true
				break
			}
			if len(result.Users) != 2 || result.NextAfter != after {
				t.Fatalf("invalid complete-page cursor: %+v", result)
			}
			values.Set("after", strconv.FormatInt(result.NextAfter, 10))
			values.Set("generation", result.Generation)
		}
		if !finished || !slices.Equal(collected, []int64{1, 2, 5000, 9000, 10000}) {
			t.Fatalf("pagination did not exhaust the available accounts exactly once: %v", collected)
		}
	})

	t.Run("raw details and null metrics", func(t *testing.T) {
		for _, id := range []int64{1, 5000, 9000, 10000} {
			body := producerContractRequest(t, handler, "/users/"+strconv.FormatInt(id, 10), http.StatusOK)
			var detail struct {
				Schema     int    `json:"schema"`
				Generation string `json:"generation"`
				User       Record `json:"user"`
			}
			if err := json.Unmarshal(body, &detail); err != nil {
				t.Fatal(err)
			}
			if detail.Schema != 1 || detail.Generation != published.Generation || detail.User.GitHub.ID != id {
				t.Fatalf("wrong detail for numeric ID %d: %s", id, body)
			}
			if id == 1 && (detail.User.GitHub.Name == nil || *detail.User.GitHub.Name != "İΣΟΣ") {
				t.Fatal("detail altered the original Unicode name")
			}
			if id == 9000 {
				var raw struct {
					User struct {
						GitHub map[string]json.RawMessage `json:"github"`
					} `json:"user"`
				}
				if err := json.Unmarshal(body, &raw); err != nil {
					t.Fatal(err)
				}
				for _, field := range []string{"followers", "following", "public_repos", "public_gists"} {
					if string(raw.User.GitHub[field]) != "null" {
						t.Fatalf("pending %s was omitted or changed from null: %s", field, body)
					}
				}
			}
			if id == 10000 && (detail.User.GitHub.Login != "dependabot[bot]" || detail.User.GitHub.Type != "Bot") {
				t.Fatal("detail altered the original Bot identity")
			}
		}
		producerContractRequest(t, handler, "/users/6000", http.StatusNotFound)
	})
}
