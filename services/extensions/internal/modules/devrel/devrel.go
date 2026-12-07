// Copyright (C) 2026 LIghtJUNction. SPDX-License-Identifier: AGPL-3.0-or-later.
package devrel

import (
	"context"
	"crypto/sha256"
	"encoding/hex"
	"encoding/json"
	"errors"
	"fmt"
	"io"
	"net/http"
	"net/url"
	"regexp"
	"slices"
	"strconv"
	"strings"
	"sync"
	"time"
	"unicode"
)

const (
	maxJSONBytes = 64 << 20
	cacheBytes   = 32 << 20
	scanBuckets  = 64
)

var (
	errNotIndexed     = errors.New("GitHub account is not indexed")
	errMissing        = errors.New("DevRel snapshot file is unavailable")
	errChanged        = errors.New("DevRel index has changed")
	repositoryPattern = regexp.MustCompile(`^https://github\.com/[A-Za-z0-9_.-]+/[A-Za-z0-9_.-]+$`)
	loginPattern      = regexp.MustCompile(`^[A-Za-z0-9_][A-Za-z0-9_-]{0,38}(\[bot\])?$`)
)

type Counts struct {
	Indexed     int64 `json:"indexed"`
	Ready       int64 `json:"ready"`
	Pending     int64 `json:"pending"`
	Unavailable int64 `json:"unavailable"`
}

type BucketRef struct {
	ID           int64  `json:"id"`
	Count        int64  `json:"count"`
	Ready        int64  `json:"ready"`
	Unavailable  int64  `json:"unavailable"`
	MinID        int64  `json:"min_id"`
	MaxID        int64  `json:"max_id"`
	Path         string `json:"path"`
	MinFollowers *int64 `json:"min_followers"`
	MaxFollowers *int64 `json:"max_followers"`
	MinRepos     *int64 `json:"min_repos"`
	MaxRepos     *int64 `json:"max_repos"`
}

type Manifest struct {
	Schema      int               `json:"schema"`
	Generation  string            `json:"generation"`
	GeneratedAt string            `json:"generated_at"`
	BucketSize  int64             `json:"bucket_size"`
	Counts      Counts            `json:"counts"`
	Sync        json.RawMessage   `json:"sync"`
	Buckets     []BucketRef       `json:"buckets"`
	Terms       map[string]string `json:"terms"`
	Source      json.RawMessage   `json:"source"`
}

type GitHubUser struct {
	ID          int64   `json:"id"`
	Login       string  `json:"login"`
	Type        string  `json:"type"`
	AvatarURL   string  `json:"avatar_url"`
	HTMLURL     string  `json:"html_url"`
	Name        *string `json:"name"`
	Bio         *string `json:"bio"`
	Company     *string `json:"company"`
	Location    *string `json:"location"`
	Blog        *string `json:"blog"`
	PublicRepos *int64  `json:"public_repos"`
	PublicGists *int64  `json:"public_gists"`
	Followers   *int64  `json:"followers"`
	Following   *int64  `json:"following"`
	CreatedAt   *string `json:"created_at"`
	UpdatedAt   *string `json:"updated_at"`
}

type Metadata struct {
	Status    string  `json:"status"`
	SourceURL string  `json:"source_url"`
	CheckedAt *string `json:"checked_at"`
	FetchedAt *string `json:"fetched_at"`
	ETag      *string `json:"etag"`
}

type Record struct {
	GitHub GitHubUser `json:"github"`
	Meta   Metadata   `json:"meta"`
}

type bucket struct {
	Schema int      `json:"schema"`
	ID     int64    `json:"id"`
	Users  []Record `json:"users"`
}

type SearchResult struct {
	Schema         int             `json:"schema"`
	Generation     string          `json:"generation"`
	GeneratedAt    string          `json:"generated_at"`
	Counts         Counts          `json:"counts"`
	Sync           json.RawMessage `json:"sync"`
	Users          []Record        `json:"users"`
	HasMore        bool            `json:"has_more"`
	NextAfter      int64           `json:"next_after"`
	ScannedBuckets int             `json:"scanned_buckets"`
	Partial        bool            `json:"partial"`
}

type cacheEntry struct {
	body    []byte
	expires time.Time
	used    uint64
}

// Module reads public JSON only. It holds no GitHub write credential, user
// credential, database connection, or crawler authority.
type Module struct {
	base       *url.URL
	repository string
	client     *http.Client
	mu         sync.Mutex
	cache      map[string]cacheEntry
	cacheSize  int
	clock      uint64
}

func Validate(siteURL, repository string) error {
	u, err := url.Parse(siteURL)
	if err != nil || u.Scheme != "https" || !strings.HasSuffix(u.Hostname(), ".github.io") ||
		u.Port() != "" || u.User != nil || u.RawQuery != "" || u.Fragment != "" ||
		!strings.HasSuffix(u.Path, "/") || !repositoryPattern.MatchString(repository) {
		return errors.New("devrel requires an explicit HTTPS GitHub Pages site_url ending in / and a GitHub repository URL")
	}
	return nil
}

func New(siteURL, repository string) (*Module, error) {
	if err := Validate(siteURL, repository); err != nil {
		return nil, err
	}
	base, _ := url.Parse(siteURL)
	m := newModule(base, repository, &http.Client{Timeout: 15 * time.Second})
	m.client.CheckRedirect = func(req *http.Request, via []*http.Request) error {
		if len(via) >= 5 || req.URL.Scheme != "https" || req.URL.User != nil {
			return errors.New("invalid DevRel data redirect")
		}
		if req.URL.Host == base.Host && strings.HasPrefix(req.URL.Path, base.Path) {
			return nil
		}
		host := req.URL.Hostname()
		if host == "release-assets.githubusercontent.com" || host == "objects.githubusercontent.com" {
			return nil
		}
		return errors.New("DevRel data redirected outside its public dataset")
	}
	return m, nil
}

func newModule(base *url.URL, repository string, client *http.Client) *Module {
	return &Module{base: base, repository: repository, client: client, cache: make(map[string]cacheEntry)}
}

func (*Module) Name() string            { return "devrel" }
func (m *Module) Handler() http.Handler { return m }

func (m *Module) resolve(path string) (string, error) {
	ref, err := url.Parse(path)
	if err != nil || ref.User != nil || ref.RawQuery != "" || ref.Fragment != "" {
		return "", errors.New("invalid DevRel dataset path")
	}
	if ref.IsAbs() {
		if ref.Scheme != "https" || !strings.HasPrefix(ref.String(), m.repository+"/releases/download/") ||
			!strings.HasSuffix(ref.Path, ".json") {
			return "", errors.New("DevRel asset is outside the configured repository")
		}
		return ref.String(), nil
	}
	if strings.HasPrefix(path, "/") || strings.Contains(ref.Path, "..") || !strings.HasSuffix(path, ".json") {
		return "", errors.New("invalid relative DevRel dataset path")
	}
	resolved := m.base.ResolveReference(ref)
	if resolved.Host != m.base.Host || !strings.HasPrefix(resolved.Path, m.base.Path) {
		return "", errors.New("DevRel path escaped its configured site")
	}
	return resolved.String(), nil
}

func (m *Module) forgetManifest() {
	key, _ := m.resolve("manifest.json")
	m.mu.Lock()
	if entry, ok := m.cache[key]; ok {
		m.cacheSize -= len(entry.body)
		delete(m.cache, key)
	}
	m.mu.Unlock()
}

func (m *Module) read(ctx context.Context, path string, out any) error {
	key, err := m.resolve(path)
	if err != nil {
		return err
	}
	m.mu.Lock()
	if entry, ok := m.cache[key]; ok {
		if time.Now().Before(entry.expires) {
			m.clock++
			entry.used = m.clock
			m.cache[key] = entry
			body := entry.body
			m.mu.Unlock()
			return json.Unmarshal(body, out)
		}
		m.cacheSize -= len(entry.body)
		delete(m.cache, key)
	}
	m.mu.Unlock()
	req, err := http.NewRequestWithContext(ctx, http.MethodGet, key, nil)
	if err != nil {
		return err
	}
	req.Header.Set("Accept", "application/json")
	req.Header.Set("User-Agent", "LMM-DevRel/1")
	response, err := m.client.Do(req)
	if err != nil {
		return err
	}
	defer response.Body.Close()
	if response.StatusCode == http.StatusNotFound {
		return errMissing
	}
	if response.StatusCode != http.StatusOK {
		return fmt.Errorf("DevRel data returned HTTP %d", response.StatusCode)
	}
	body, err := io.ReadAll(io.LimitReader(response.Body, maxJSONBytes+1))
	if err != nil || len(body) > maxJSONBytes {
		return errors.New("DevRel data exceeds the supported JSON size")
	}
	if err := json.Unmarshal(body, out); err != nil {
		return errors.New("invalid DevRel JSON")
	}
	if len(body) <= cacheBytes {
		ttl := 24 * time.Hour
		if path == "manifest.json" {
			ttl = 30 * time.Second
		}
		m.mu.Lock()
		if old, exists := m.cache[key]; exists {
			m.cacheSize -= len(old.body)
			delete(m.cache, key)
		}
		for m.cacheSize+len(body) > cacheBytes || len(m.cache) >= 128 {
			oldest := ""
			var used uint64 = ^uint64(0)
			for name, entry := range m.cache {
				if entry.used < used {
					oldest = name
					used = entry.used
				}
			}
			if oldest == "" {
				break
			}
			m.cacheSize -= len(m.cache[oldest].body)
			delete(m.cache, oldest)
		}
		m.clock++
		m.cache[key] = cacheEntry{body: body, expires: time.Now().Add(ttl), used: m.clock}
		m.cacheSize += len(body)
		m.mu.Unlock()
	}
	return nil
}

func (m *Module) manifest(ctx context.Context) (Manifest, error) {
	var result Manifest
	err := m.read(ctx, "manifest.json", &result)
	if err != nil {
		return result, err
	}
	if result.Schema != 1 || result.Generation == "" || (result.BucketSize < 256 || result.BucketSize > 16384 || result.BucketSize&(result.BucketSize-1) != 0) ||
		result.Counts.Indexed < 0 || result.Counts.Ready < 0 || result.Counts.Pending < 0 || result.Counts.Unavailable < 0 ||
		result.Counts.Indexed != result.Counts.Ready+result.Counts.Pending+result.Counts.Unavailable {
		return result, errors.New("invalid DevRel manifest")
	}
	slices.SortFunc(result.Buckets, func(a, b BucketRef) int {
		if a.ID < b.ID {
			return -1
		}
		if a.ID > b.ID {
			return 1
		}
		return 0
	})
	var totals Counts
	for i, ref := range result.Buckets {
		if ref.ID < 0 || ref.MinID < 0 || ref.MaxID < ref.MinID || ref.Count <= 0 || ref.Count > result.BucketSize || ref.Ready < 0 || ref.Unavailable < 0 || ref.Ready+ref.Unavailable > ref.Count || ref.MinID/result.BucketSize != ref.ID || ref.MaxID/result.BucketSize != ref.ID || (i > 0 && result.Buckets[i-1].ID == ref.ID) {
			return result, errors.New("invalid DevRel bucket directory")
		}
		totals.Indexed += ref.Count
		totals.Ready += ref.Ready
		totals.Unavailable += ref.Unavailable
	}
	totals.Pending = totals.Indexed - totals.Ready - totals.Unavailable
	if totals != result.Counts {
		return result, errors.New("DevRel manifest totals do not match its buckets")
	}
	return result, nil
}

func normalize(value string) string { return strings.Map(unicode.ToLower, value) }
func value(s *string) string {
	if s == nil {
		return ""
	}
	return *s
}
func fields(user GitHubUser) []string {
	return []string{user.Login, value(user.Name), value(user.Bio), value(user.Company), value(user.Location), value(user.Blog), user.Type}
}

// At most three spaced grams per predicate bound index requests. Every result
// is checked against the complete original predicate before it is returned.
func grams(needle string) []string {
	runes := []rune(normalize(needle))
	if len(runes) == 0 {
		return nil
	}
	if len(runes) <= 3 {
		return []string{string(runes)}
	}
	positions := []int{0, (len(runes) - 3) / 2, len(runes) - 3}
	result := []string{}
	for _, at := range positions {
		gram := string(runes[at : at+3])
		if !slices.Contains(result, gram) {
			result = append(result, gram)
		}
	}
	return result
}

func termPath(manifest Manifest, gram string) string {
	digest := sha256.Sum256([]byte(gram))
	key := hex.EncodeToString(digest[:])
	for n := len(key); n >= 2; n-- {
		if path, ok := manifest.Terms[key[:n]]; ok {
			return path
		}
	}
	return ""
}

type query struct {
	Text, Login, Company, Location, Type, Profile, Generation string
	MinFollowers, MaxFollowers, MinRepos, MaxRepos            *int64
	CreatedFrom, CreatedTo                                    *time.Time
	After                                                     int64
	Limit                                                     int
}

func parseQuery(values url.Values) (query, error) {
	q := query{Limit: 20}
	allowed := map[string]bool{"q": true, "login": true, "company": true, "location": true, "type": true, "profile": true,
		"min_followers": true, "max_followers": true, "min_repos": true, "max_repos": true,
		"created_from": true, "created_to": true, "after": true, "generation": true, "limit": true}
	for key, items := range values {
		if !allowed[key] || len(items) != 1 || len([]rune(items[0])) > 256 {
			return q, fmt.Errorf("invalid query parameter: %s", key)
		}
	}
	q.Text = strings.TrimSpace(values.Get("q"))
	q.Login = strings.TrimSpace(values.Get("login"))
	q.Company = strings.TrimSpace(values.Get("company"))
	q.Location = strings.TrimSpace(values.Get("location"))
	q.Profile = values.Get("profile")
	q.Generation = values.Get("generation")
	switch strings.ToLower(values.Get("type")) {
	case "":
	case "user":
		q.Type = "User"
	case "organization":
		q.Type = "Organization"
	case "bot":
		q.Type = "Bot"
	default:
		return q, errors.New("invalid account type")
	}
	if q.Login != "" && !loginPattern.MatchString(q.Login) {
		return q, errors.New("invalid GitHub login")
	}
	if q.Profile != "" && q.Profile != "ready" && q.Profile != "pending" {
		return q, errors.New("invalid profile filter")
	}
	if len(strings.Fields(q.Text)) > 8 {
		return q, errors.New("use up to eight search terms")
	}
	for key, target := range map[string]**int64{"min_followers": &q.MinFollowers, "max_followers": &q.MaxFollowers, "min_repos": &q.MinRepos, "max_repos": &q.MaxRepos} {
		if raw := values.Get(key); raw != "" {
			n, err := strconv.ParseInt(raw, 10, 64)
			if err != nil || n < 0 || n > 9007199254740991 {
				return q, fmt.Errorf("invalid %s", key)
			}
			*target = &n
		}
	}
	if q.MinFollowers != nil && q.MaxFollowers != nil && *q.MinFollowers > *q.MaxFollowers {
		return q, errors.New("minimum followers exceeds maximum")
	}
	if q.MinRepos != nil && q.MaxRepos != nil && *q.MinRepos > *q.MaxRepos {
		return q, errors.New("minimum repositories exceeds maximum")
	}
	for key, target := range map[string]**time.Time{"created_from": &q.CreatedFrom, "created_to": &q.CreatedTo} {
		if raw := values.Get(key); raw != "" {
			date, err := time.Parse("2006-01-02", raw)
			if err != nil {
				return q, fmt.Errorf("invalid %s", key)
			}
			*target = &date
		}
	}
	if q.CreatedFrom != nil && q.CreatedTo != nil && q.CreatedFrom.After(*q.CreatedTo) {
		return q, errors.New("start date exceeds end date")
	}
	if raw := values.Get("after"); raw != "" {
		n, err := strconv.ParseInt(raw, 10, 64)
		if err != nil || n < 0 || n > 9007199254740991 {
			return q, errors.New("invalid cursor")
		}
		q.After = n
	}
	if raw := values.Get("limit"); raw != "" {
		n, err := strconv.Atoi(raw)
		if err != nil || n < 1 || n > 50 {
			return q, errors.New("limit must be between 1 and 50")
		}
		q.Limit = n
	}
	return q, nil
}

func inRange(n, minimum, maximum *int64) bool {
	if minimum == nil && maximum == nil {
		return true
	}
	return n != nil && (minimum == nil || *n >= *minimum) && (maximum == nil || *n <= *maximum)
}

func (q query) matches(record Record) bool {
	u := record.GitHub
	if u.ID <= q.After || record.Meta.Status == "unavailable" ||
		(q.Profile != "" && record.Meta.Status != q.Profile) ||
		(q.Type != "" && u.Type != q.Type) ||
		(q.Login != "" && !strings.Contains(normalize(u.Login), normalize(q.Login))) ||
		!strings.Contains(normalize(value(u.Company)), normalize(q.Company)) ||
		!strings.Contains(normalize(value(u.Location)), normalize(q.Location)) ||
		!inRange(u.Followers, q.MinFollowers, q.MaxFollowers) || !inRange(u.PublicRepos, q.MinRepos, q.MaxRepos) {
		return false
	}
	if q.CreatedFrom != nil || q.CreatedTo != nil {
		created, err := time.Parse(time.RFC3339, value(u.CreatedAt))
		if err != nil {
			return false
		}
		if q.CreatedFrom != nil && created.Before(*q.CreatedFrom) {
			return false
		}
		if q.CreatedTo != nil && !created.Before(q.CreatedTo.AddDate(0, 0, 1)) {
			return false
		}
	}
	for _, word := range strings.Fields(normalize(q.Text)) {
		found := false
		for _, field := range fields(u) {
			if strings.Contains(normalize(field), word) {
				found = true
				break
			}
		}
		if !found {
			return false
		}
	}
	return true
}

func (q query) possible(ref BucketRef) bool {
	if ref.MaxID <= q.After || ref.Count == ref.Unavailable {
		return false
	}
	if q.Profile == "ready" && ref.Ready == 0 {
		return false
	}
	if q.Profile == "pending" && ref.Count-ref.Ready-ref.Unavailable == 0 {
		return false
	}
	for _, bounds := range [][4]*int64{{q.MinFollowers, q.MaxFollowers, ref.MinFollowers, ref.MaxFollowers}, {q.MinRepos, q.MaxRepos, ref.MinRepos, ref.MaxRepos}} {
		if bounds[0] != nil && (bounds[3] == nil || *bounds[3] < *bounds[0]) {
			return false
		}
		if bounds[1] != nil && (bounds[2] == nil || *bounds[2] > *bounds[1]) {
			return false
		}
	}
	return true
}

func (m *Module) candidates(ctx context.Context, manifest Manifest, q query) (map[int64]bool, error) {
	needles := append(strings.Fields(q.Text), q.Login, q.Company, q.Location, q.Type)
	var candidates map[int64]bool
	shards := map[string]map[string][]int64{}
	seen := map[string]bool{}
	for _, needle := range needles {
		for _, gram := range grams(needle) {
			if seen[gram] {
				continue
			}
			seen[gram] = true
			path := termPath(manifest, gram)
			if path == "" {
				return map[int64]bool{}, nil
			}
			terms, ok := shards[path]
			if !ok {
				var shard struct {
					Schema int                `json:"schema"`
					Terms  map[string][]int64 `json:"terms"`
				}
				if err := m.read(ctx, path, &shard); err != nil {
					return nil, err
				}
				if shard.Schema != 1 {
					return nil, errors.New("invalid DevRel term shard")
				}
				terms = shard.Terms
				shards[path] = terms
			}
			current := make(map[int64]bool, len(terms[gram]))
			for _, id := range terms[gram] {
				current[id] = true
			}
			if candidates == nil {
				candidates = current
			} else {
				for id := range candidates {
					if !current[id] {
						delete(candidates, id)
					}
				}
			}
			if len(candidates) == 0 {
				return candidates, nil
			}
		}
	}
	return candidates, nil
}

func (m *Module) loadBucket(ctx context.Context, ref BucketRef, bucketSize int64) (bucket, error) {
	var data bucket
	if err := m.read(ctx, ref.Path, &data); err != nil {
		return data, err
	}
	if data.Schema != 1 || data.ID != ref.ID || int64(len(data.Users)) > bucketSize || int64(len(data.Users)) != ref.Count {
		return data, errors.New("invalid DevRel user bucket")
	}
	slices.SortFunc(data.Users, func(a, b Record) int {
		if a.GitHub.ID < b.GitHub.ID {
			return -1
		}
		if a.GitHub.ID > b.GitHub.ID {
			return 1
		}
		return 0
	})
	var ready, unavailable int64
	for i, record := range data.Users {
		if record.Meta.Status == "ready" {
			ready++
		}
		if record.Meta.Status == "unavailable" {
			unavailable++
		}
		if record.GitHub.ID <= 0 || record.GitHub.ID/bucketSize != ref.ID ||
			(i > 0 && data.Users[i-1].GitHub.ID == record.GitHub.ID) ||
			(record.Meta.Status != "ready" && record.Meta.Status != "pending" && record.Meta.Status != "unavailable") {
			return data, errors.New("invalid DevRel account identity")
		}
	}
	if len(data.Users) == 0 || data.Users[0].GitHub.ID != ref.MinID ||
		data.Users[len(data.Users)-1].GitHub.ID != ref.MaxID || ready != ref.Ready || unavailable != ref.Unavailable {
		return data, errors.New("DevRel bucket does not match its directory")
	}
	return data, nil
}

func (m *Module) search(ctx context.Context, q query) (SearchResult, error) {
	manifest, err := m.manifest(ctx)
	if err != nil {
		return SearchResult{}, err
	}
	if q.Generation != "" && q.Generation != manifest.Generation {
		return SearchResult{}, errChanged
	}
	result := SearchResult{Schema: 1, Generation: manifest.Generation, GeneratedAt: manifest.GeneratedAt,
		Counts: manifest.Counts, Sync: manifest.Sync, Users: []Record{}}
	candidates, err := m.candidates(ctx, manifest, q)
	if err != nil {
		return result, err
	}
	started := time.Now()
	lastScanned := q.After
	for _, ref := range manifest.Buckets {
		if !q.possible(ref) || (candidates != nil && !candidates[ref.ID]) {
			continue
		}
		if result.ScannedBuckets >= scanBuckets || time.Since(started) > 15*time.Second {
			result.Partial = true
			result.HasMore = true
			result.NextAfter = lastScanned
			return result, nil
		}
		data, err := m.loadBucket(ctx, ref, manifest.BucketSize)
		if err != nil {
			return result, err
		}
		result.ScannedBuckets++
		for _, record := range data.Users {
			if !q.matches(record) {
				continue
			}
			if len(result.Users) == q.Limit {
				result.HasMore = true
				result.NextAfter = result.Users[len(result.Users)-1].GitHub.ID
				return result, nil
			}
			result.Users = append(result.Users, record)
		}
		lastScanned = ref.MaxID
	}
	return result, nil
}

func (m *Module) user(ctx context.Context, id int64) (any, error) {
	manifest, err := m.manifest(ctx)
	if err != nil {
		return nil, err
	}
	for _, ref := range manifest.Buckets {
		if ref.ID != id/manifest.BucketSize {
			continue
		}
		data, err := m.loadBucket(ctx, ref, manifest.BucketSize)
		if err != nil {
			return nil, err
		}
		for _, record := range data.Users {
			if record.GitHub.ID == id && record.Meta.Status != "unavailable" {
				return map[string]any{"schema": 1, "generation": manifest.Generation, "user": record}, nil
			}
		}
		break
	}
	return nil, errNotIndexed
}

func writeJSON(w http.ResponseWriter, status int, payload any) {
	w.Header().Set("Content-Type", "application/json; charset=utf-8")
	w.Header().Set("X-Content-Type-Options", "nosniff")
	if w.Header().Get("Cache-Control") == "" {
		w.Header().Set("Cache-Control", "public, max-age=15")
	}
	w.WriteHeader(status)
	_ = json.NewEncoder(w).Encode(payload)
}

func failure(w http.ResponseWriter, status int, code, message string) {
	w.Header().Set("Cache-Control", "no-store")
	writeJSON(w, status, map[string]any{"error": map[string]string{"code": code, "message": message}})
}

func (m *Module) ServeHTTP(w http.ResponseWriter, r *http.Request) {
	if r.Method != http.MethodGet && r.Method != http.MethodHead {
		w.Header().Set("Allow", "GET, HEAD")
		failure(w, http.StatusMethodNotAllowed, "method_not_allowed", "DevRel is read-only")
		return
	}
	ctx, cancel := context.WithTimeout(r.Context(), 30*time.Second)
	defer cancel()
	var payload any
	var err error
	switch {
	case r.URL.Path == "/search":
		values, decodeErr := url.ParseQuery(r.URL.RawQuery)
		if decodeErr != nil {
			failure(w, 400, "invalid_query", "Invalid URL query encoding")
			return
		}
		q, parseErr := parseQuery(values)
		if parseErr != nil {
			failure(w, 400, "invalid_query", parseErr.Error())
			return
		}
		payload, err = m.search(ctx, q)
		if errors.Is(err, errMissing) {
			m.forgetManifest()
			payload, err = m.search(ctx, q)
		}
	case r.URL.Path == "/manifest":
		payload, err = m.manifest(ctx)
	case strings.HasPrefix(r.URL.Path, "/users/"):
		id, parseErr := strconv.ParseInt(strings.TrimPrefix(r.URL.Path, "/users/"), 10, 64)
		if parseErr != nil || id <= 0 {
			failure(w, 400, "invalid_user", "Invalid GitHub account ID")
			return
		}
		payload, err = m.user(ctx, id)
		if errors.Is(err, errMissing) {
			m.forgetManifest()
			payload, err = m.user(ctx, id)
		}
		if errors.Is(err, errNotIndexed) {
			failure(w, 404, "user_not_indexed", "This account is not available in the current index")
			return
		}

	default:
		failure(w, 404, "not_found", "Unknown DevRel endpoint")
		return
	}
	if errors.Is(err, errChanged) {
		failure(w, 409, "devrel_snapshot_changed", "The index changed. Restart from the first page.")
		return
	}
	if err != nil {
		failure(w, 502, "devrel_unavailable", "The public DevRel dataset is temporarily unavailable.")
		return
	}
	writeJSON(w, 200, payload)
}
