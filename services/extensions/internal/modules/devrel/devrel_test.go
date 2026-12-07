// Copyright (C) 2026 LIghtJUNction. SPDX-License-Identifier: AGPL-3.0-or-later.
package devrel

import (
	"crypto/sha256"
	"encoding/hex"
	"encoding/json"
	"net/http"
	"net/http/httptest"
	"net/url"
	"sort"
	"strconv"
	"strings"
	"sync"
	"testing"
)

func textPointer(s string) *string { return &s }
func numberPointer(n int64) *int64 { return &n }

func fixtureRecord(id int64, login, name, location string, followers *int64, status string) Record {
	return Record{GitHub: GitHubUser{ID: id, Login: login, Type: "User", HTMLURL: "https://github.com/" + login,
		Name: textPointer(name), Bio: textPointer("Rust 开发者"), Company: textPointer("Example"), Location: textPointer(location),
		Followers: followers, PublicRepos: numberPointer(4), CreatedAt: textPointer("2020-01-01T00:00:00Z")},
		Meta: Metadata{Status: status, SourceURL: "https://api.github.com/user/" + strconv.FormatInt(id, 10)}}
}

func fixture(t *testing.T, records []Record) (*Module, map[string]any, *sync.Mutex, map[string]int) {
	t.Helper()
	files := map[string]any{}
	hits := map[string]int{}
	lock := &sync.Mutex{}
	groups := map[int64][]Record{}
	allTerms := map[string]map[int64]bool{}
	counts := Counts{Indexed: int64(len(records))}
	for _, record := range records {
		id := record.GitHub.ID / 256
		groups[id] = append(groups[id], record)
		switch record.Meta.Status {
		case "ready":
			counts.Ready++
		case "pending":
			counts.Pending++
		case "unavailable":
			counts.Unavailable++
		}
		if record.Meta.Status == "unavailable" {
			continue
		}
		for _, field := range fields(record.GitHub) {
			runes := []rune(normalize(field))
			for n := 1; n <= 3; n++ {
				for start := 0; start+n <= len(runes); start++ {
					term := string(runes[start : start+n])
					if allTerms[term] == nil {
						allTerms[term] = map[int64]bool{}
					}
					allTerms[term][id] = true
				}
			}
		}
	}
	manifest := Manifest{Schema: 1, Generation: "snapshot-one", GeneratedAt: "2026-12-08T00:00:00Z",
		BucketSize: 256, Counts: counts, Terms: map[string]string{}, Sync: json.RawMessage(`{"discovery_since":900,"last_success_at":"2026-12-08T00:00:00Z"}`),
		Source: json.RawMessage(`{"repository":"https://github.com/example/devrel","api":"https://api.github.com"}`)}
	for id, users := range groups {
		path := "buckets/" + strconv.FormatInt(id, 10) + ".one.json"
		files["/"+path] = bucket{Schema: 1, ID: id, Users: users}
		ref := BucketRef{ID: id, Path: path, Count: int64(len(users)), MinID: users[0].GitHub.ID, MaxID: users[0].GitHub.ID}
		for _, record := range users {
			if record.GitHub.ID < ref.MinID {
				ref.MinID = record.GitHub.ID
			}
			if record.GitHub.ID > ref.MaxID {
				ref.MaxID = record.GitHub.ID
			}
			if record.Meta.Status == "unavailable" {
				ref.Unavailable++
				continue
			}
			if record.Meta.Status == "ready" {
				ref.Ready++
			}
			for _, pair := range []struct {
				n        *int64
				min, max **int64
			}{{record.GitHub.Followers, &ref.MinFollowers, &ref.MaxFollowers}, {record.GitHub.PublicRepos, &ref.MinRepos, &ref.MaxRepos}} {
				if pair.n == nil {
					continue
				}
				if *pair.min == nil || *pair.n < **pair.min {
					*pair.min = numberPointer(*pair.n)
				}
				if *pair.max == nil || *pair.n > **pair.max {
					*pair.max = numberPointer(*pair.n)
				}
			}
		}
		manifest.Buckets = append(manifest.Buckets, ref)
	}
	// Separate term files in the fixture exercise longest-prefix lookup too.
	for term, ids := range allTerms {
		digest := termDigest(term)
		path := "terms/" + digest + ".json"
		numbers := []int64{}
		for id := range ids {
			numbers = append(numbers, id)
		}
		sort.Slice(numbers, func(i, j int) bool { return numbers[i] < numbers[j] })
		manifest.Terms[digest] = path
		files["/"+path] = map[string]any{"schema": 1, "terms": map[string][]int64{term: numbers}}
	}
	files["/manifest.json"] = manifest
	server := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		lock.Lock()
		defer lock.Unlock()
		hits[r.URL.Path]++
		payload, exists := files[r.URL.Path]
		if !exists {
			http.NotFound(w, r)
			return
		}
		w.Header().Set("Content-Type", "application/json")
		_ = json.NewEncoder(w).Encode(payload)
	}))
	t.Cleanup(server.Close)
	base, _ := url.Parse(server.URL + "/")
	return newModule(base, "https://github.com/example/devrel", server.Client()), files, lock, hits
}

func termDigest(term string) string {
	// resolve via the same published contract, with a full hash prefix.
	digest := sha256.Sum256([]byte(term))
	return hex.EncodeToString(digest[:])
}

func call(t *testing.T, m *Module, path string) (int, SearchResult, http.Header) {
	t.Helper()
	recorder := httptest.NewRecorder()
	m.ServeHTTP(recorder, httptest.NewRequest(http.MethodGet, path, nil))
	var result SearchResult
	if recorder.Code == 200 && strings.HasPrefix(path, "/search") {
		if err := json.Unmarshal(recorder.Body.Bytes(), &result); err != nil {
			t.Fatal(err)
		}
	}
	return recorder.Code, result, recorder.Header()
}

func TestDevRelIntersectionRawMetricsAndSparseReads(t *testing.T) {
	records := []Record{
		fixtureRecord(1, "alice", "Alice", "China", numberPointer(0), "ready"),
		fixtureRecord(2, "bob", "Bob", "", nil, "pending"),
		fixtureRecord(257, "charlie", "Charlie", "上海", numberPointer(12), "ready"),
		fixtureRecord(258, "ghost", "Ghost", "上海", numberPointer(99), "unavailable"),
		fixtureRecord(513, "delta", "开发者丁", "北京", numberPointer(7), "ready"),
	}
	m, _, lock, hits := fixture(t, records)
	status, result, _ := call(t, m, "/search?q=ALICE&min_followers=0&max_followers=0")
	if status != 200 || len(result.Users) != 1 || result.Users[0].GitHub.ID != 1 {
		t.Fatalf("exact zero or case folding failed: %d %+v", status, result)
	}
	lock.Lock()
	irrelevant := hits["/buckets/1.one.json"] + hits["/buckets/2.one.json"]
	lock.Unlock()
	if irrelevant != 0 {
		t.Fatal("search loaded unrelated account buckets")
	}
	_, result, _ = call(t, m, "/search?q=alice+charlie")
	if len(result.Users) != 0 {
		t.Fatal("AND search combined words from different people")
	}
	_, result, _ = call(t, m, "/search?q=rust&location="+url.QueryEscape("上海")+"&type=user")
	if len(result.Users) != 1 || result.Users[0].GitHub.ID != 257 {
		t.Fatalf("Unicode/field filter failed: %+v", result.Users)
	}
	_, result, _ = call(t, m, "/search?profile=pending&max_followers=0")
	if len(result.Users) != 0 {
		t.Fatal("unknown metric was coerced to zero")
	}
	_, result, _ = call(t, m, "/search?q="+url.QueryEscape("开发者丁"))
	if len(result.Users) != 1 || result.Users[0].GitHub.ID != 513 {
		t.Fatal("Unicode substring missing")
	}
}

func TestDevRelStableCursorAndChangedSnapshot(t *testing.T) {
	m, files, lock, _ := fixture(t, []Record{
		fixtureRecord(513, "c", "C", "", numberPointer(3), "ready"),
		fixtureRecord(1, "a", "A", "", numberPointer(1), "ready"),
		fixtureRecord(257, "b", "B", "", numberPointer(2), "ready"),
	})
	_, first, _ := call(t, m, "/search?limit=1")
	if len(first.Users) != 1 || first.Users[0].GitHub.ID != 1 || first.NextAfter != 1 || !first.HasMore {
		t.Fatalf("first cursor: %+v", first)
	}
	_, second, _ := call(t, m, "/search?limit=1&after=1&generation=snapshot-one")
	if second.Users[0].GitHub.ID != 257 || second.NextAfter != 257 {
		t.Fatalf("second cursor: %+v", second)
	}
	_, third, _ := call(t, m, "/search?limit=1&after=257&generation=snapshot-one")
	if len(third.Users) != 1 || third.Users[0].GitHub.ID != 513 || third.HasMore {
		t.Fatalf("last cursor: %+v", third)
	}
	lock.Lock()
	manifest := files["/manifest.json"].(Manifest)
	manifest.Generation = "snapshot-two"
	files["/manifest.json"] = manifest
	lock.Unlock()
	m.forgetManifest()
	status, _, headers := call(t, m, "/search?after=1&generation=snapshot-one")
	if status != 409 || headers.Get("Cache-Control") != "no-store" {
		t.Fatalf("stale cursor cached or accepted: %d %v", status, headers)
	}
}

func TestDevRelInvalidQueriesAndDataFailureAreVisible(t *testing.T) {
	m, files, lock, _ := fixture(t, []Record{fixtureRecord(1, "alice", "Alice", "China", numberPointer(5), "ready")})
	for _, query := range []string{"min_followers=10%ZZ", "min_followers=-1", "min_repos=no", "min_repos=5&max_repos=2", "limit=51", "after=no", "q=a&q=b", "sort=score", "created_from=bad", "created_from=2026-01-01&created_to=2025-01-01"} {
		status, _, _ := call(t, m, "/search?"+query)
		if status != 400 {
			t.Errorf("%s returned %d", query, status)
		}
	}
	lock.Lock()
	delete(files, "/buckets/0.one.json")
	lock.Unlock()
	status, result, _ := call(t, m, "/search")
	if status != 502 || len(result.Users) != 0 {
		t.Fatal("missing data was reported as successful empty results")
	}
	recorder := httptest.NewRecorder()
	m.ServeHTTP(recorder, httptest.NewRequest(http.MethodPost, "/search", nil))
	if recorder.Code != 405 {
		t.Fatal("public reader accepted a mutation")
	}
}

func TestDevRelPartialScanContinuesWithoutFalseEmptyConclusion(t *testing.T) {
	records := []Record{}
	for i := int64(1); i <= 65; i++ {
		records = append(records, fixtureRecord(i*256+1, "user"+strconv.FormatInt(i, 10), "User", "", numberPointer(1), "ready"))
	}
	m, _, _, _ := fixture(t, records)
	_, result, _ := call(t, m, "/search?created_from=2025-01-01")
	if len(result.Users) != 0 || !result.Partial || !result.HasMore || result.NextAfter != 64*256+1 {
		t.Fatalf("partial scan cursor: %+v", result)
	}
	_, last, _ := call(t, m, "/search?created_from=2025-01-01&after="+strconv.FormatInt(result.NextAfter, 10)+"&generation=snapshot-one")
	if last.Partial || last.HasMore || last.ScannedBuckets != 1 {
		t.Fatalf("scan did not finish: %+v", last)
	}
}

func TestDevRelDatasetPathsAndRawDetail(t *testing.T) {
	m, _, _, _ := fixture(t, []Record{fixtureRecord(1, "alice", "Alice", "China", nil, "pending")})
	for _, path := range []string{"http://127.0.0.1/secret.json", "//private.test/file.json", "../secret.json", "%2e%2e/secret.json", "https://github.com/other/repo/releases/download/x/a.json", "https://github.com/example/devrel.evil/releases/download/x/a.json"} {
		if _, err := m.resolve(path); err == nil {
			t.Errorf("unsafe dataset path accepted: %s", path)
		}
	}
	if _, err := m.resolve("https://github.com/example/devrel/releases/download/data/a.json"); err != nil {
		t.Fatal(err)
	}
	recorder := httptest.NewRecorder()
	m.ServeHTTP(recorder, httptest.NewRequest(http.MethodGet, "/users/1", nil))
	if recorder.Code != 200 || !strings.Contains(recorder.Body.String(), `"followers":null`) {
		t.Fatalf("raw pending metric: %d %s", recorder.Code, recorder.Body.String())
	}
	status, _, _ := call(t, m, "/users/999")
	if status != 404 {
		t.Fatalf("unknown account returned %d", status)
	}
	if err := Validate("https://lightjunction.github.io/devrel/", "https://github.com/LIghtJUNction/devrel"); err != nil {
		t.Fatal(err)
	}
	if err := Validate("https://localhost/", "https://github.com/LIghtJUNction/devrel"); err == nil {
		t.Fatal("non-Pages source accepted")
	}
}

func TestDevRelBotLogin(t *testing.T) {
	q, err := parseQuery(url.Values{"login": {"dependabot[bot]"}, "type": {"bot"}})
	if err != nil || q.Login != "dependabot[bot]" || q.Type != "Bot" {
		t.Fatalf("bot filter rejected: %+v %v", q, err)
	}
}

func TestDevRelDynamicBucketSizeAndDescriptorValidation(t *testing.T) {
	record := fixtureRecord(513, "large-bucket", "Large", "", numberPointer(1), "ready")
	m, files, lock, _ := fixture(t, []Record{record})
	lock.Lock()
	manifest := files["/manifest.json"].(Manifest)
	manifest.BucketSize = 4096
	ref := manifest.Buckets[0]
	ref.ID = 0
	manifest.Buckets[0] = ref
	files["/manifest.json"] = manifest
	files["/"+ref.Path] = bucket{Schema: 1, ID: 0, Users: []Record{record}}
	lock.Unlock()
	status, result, _ := call(t, m, "/search")
	if status != 200 || len(result.Users) != 1 || result.Users[0].GitHub.ID != 513 {
		t.Fatalf("dynamic bucket failed: %d %+v", status, result)
	}
	for _, malformed := range []string{"manifest", "bucket"} {
		t.Run(malformed, func(t *testing.T) {
			m, files, lock, _ := fixture(t, []Record{record})
			lock.Lock()
			manifest := files["/manifest.json"].(Manifest)
			if malformed == "manifest" {
				manifest.Buckets = nil
				files["/manifest.json"] = manifest
			} else {
				ref := manifest.Buckets[0]
				files["/"+ref.Path] = bucket{Schema: 1, ID: ref.ID, Users: []Record{}}
			}
			lock.Unlock()
			status, _, _ := call(t, m, "/search")
			if status != 502 {
				t.Fatalf("inconsistent %s returned %d", malformed, status)
			}
		})
	}
}

func TestDevRelDetailRecoversAfterPagesPublication(t *testing.T) {
	record := fixtureRecord(1, "alice", "Alice", "", numberPointer(1), "ready")
	m, files, lock, _ := fixture(t, []Record{record})
	status, _, _ := call(t, m, "/manifest")
	if status != 200 {
		t.Fatal(status)
	}
	lock.Lock()
	manifest := files["/manifest.json"].(Manifest)
	oldPath := manifest.Buckets[0].Path
	manifest.Generation = "snapshot-two"
	manifest.Buckets[0].Path = "buckets/0.two.json"
	files["/manifest.json"] = manifest
	files["/buckets/0.two.json"] = bucket{Schema: 1, ID: 0, Users: []Record{record}}
	delete(files, "/"+oldPath)
	lock.Unlock()
	recorder := httptest.NewRecorder()
	m.ServeHTTP(recorder, httptest.NewRequest(http.MethodGet, "/users/1", nil))
	if recorder.Code != 200 || !strings.Contains(recorder.Body.String(), "snapshot-two") {
		t.Fatalf("detail did not recover: %d %s", recorder.Code, recorder.Body.String())
	}
}

func TestDevRelLegacyLoginAndSubstringFilter(t *testing.T) {
	record := fixtureRecord(121, "up_the_irons", "Legacy account", "", numberPointer(0), "ready")
	m, _, _, _ := fixture(t, []Record{record})
	for _, login := range []string{"up_the_irons", "_the_"} {
		status, result, _ := call(t, m, "/search?login="+url.QueryEscape(login))
		if status != 200 || len(result.Users) != 1 || result.Users[0].GitHub.Login != "up_the_irons" {
			t.Fatalf("legacy login rejected or altered: status=%d result=%+v", status, result)
		}
	}
}
