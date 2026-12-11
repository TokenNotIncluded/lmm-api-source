package composition

import (
	"context"
	"database/sql"
	"errors"
	"os"
	"path/filepath"
	"strings"
	"sync"
	"sync/atomic"
	"testing"
	"time"

	"github.com/TokenNotIncluded/lmm-api/extensions/internal/modules/store"
	"github.com/TokenNotIncluded/lmm-api/extensions/internal/modules/support"
)

type customerPGAuthority struct{}

func (customerPGAuthority) Check(_ context.Context, token string, account store.Account, _ store.Permission) (int64, error) {
	if token == fixtureCredential(account.ID) && account.Kind == "personal" {
		return account.ID, nil
	}
	return 0, store.ErrForbidden
}

type customerPGDirectory struct{}

func (customerPGDirectory) Owner(context.Context, string) (store.Account, error) {
	return store.Account{Kind: "personal", ID: 202}, nil
}
func (customerPGDirectory) Parties(context.Context, string, string) (store.Account, store.Account, error) {
	return store.Account{Kind: "personal", ID: 101}, store.Account{Kind: "personal", ID: 202}, nil
}

// This fixture provides names/credits only. It cannot prove the separate Core
// projection, which has its own real ledger integration cases in Rust.
type customerPGProjection struct{}

func (customerPGProjection) Customers(_ context.Context, _ string, seller int64, relations []support.CustomerRelationship, q string, _, _ int) ([]support.WebCustomer, error) {
	if seller != 202 || len(relations) == 0 {
		return nil, store.ErrForbidden
	}
	for _, r := range relations {
		if r.BuyerID == 101 {
			return []support.WebCustomer{{BuyerID: 101, DisplayName: "synthetic profile", PaidQuota: 12345, OrderCount: 1, ConversationID: r.ConversationID}}, nil
		}
	}
	return nil, store.ErrForbidden
}

func (p customerPGProjection) Customer(ctx context.Context, token string, seller int64, relations []support.CustomerRelationship, buyer int64) (support.WebCustomer, error) {
	rows, err := p.Customers(ctx, token, seller, relations, "", 0, 1)
	if err != nil {
		return support.WebCustomer{}, err
	}
	if len(rows) != 1 || rows[0].BuyerID != buyer {
		return support.WebCustomer{}, store.ErrForbidden
	}
	return rows[0], nil
}

func TestSupportCustomersRealPostgresAcrossIndependentPools(t *testing.T) {
	root := os.Getenv("LMM_EXTENSION_ASSEMBLY_TEST_DIR")
	if root == "" {
		t.Skip("requires newly owned synthetic extension PostgreSQL fixture")
	}
	ctx := context.Background()
	cfg := StorageConfig{Component: "support", URLFile: filepath.Join(root, "support.url"), Database: "lmm_support_assembly_test"}
	first, err := openStorage(ctx, cfg)
	if err != nil {
		t.Fatal(err)
	}
	defer first.Close()
	second, err := openStorage(ctx, cfg)
	if err != nil {
		t.Fatal(err)
	}
	defer second.Close()
	checkCustomerPools(t, first, second)
}

// Exercise the same concurrent customer tool without requiring a complete
// assembled deployment. CI owns a fresh, dedicated database for this case.
func TestSupportCustomersIsolatedPostgres(t *testing.T) {
	dsn := os.Getenv("LMM_SUPPORT_TEST_DSN")
	if dsn == "" {
		t.Skip("requires a fresh lmm_support_ci_test database")
	}
	open := func() *sql.DB {
		t.Helper()
		db, err := sql.Open("postgres", dsn)
		if err != nil {
			t.Fatal(err)
		}
		t.Cleanup(func() { _ = db.Close() })
		var name string
		if err = db.QueryRow("SELECT current_database()").Scan(&name); err != nil || name != "lmm_support_ci_test" {
			t.Fatal("requires the dedicated support CI database")
		}
		return db
	}
	first, second := open(), open()
	if _, err := first.Exec(support.Schema); err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() { _, _ = first.Exec("DROP SCHEMA lmm_support CASCADE") })
	checkCustomerPools(t, first, second)
	t.Run("message continuity", func(t *testing.T) {
		checkSupportMessages(t, first, second)
	})
}

func checkCustomerPools(t *testing.T, first, second *sql.DB) {
	t.Helper()
	ctx := context.Background()
	repo, err := support.NewPostgres(first)
	if err != nil {
		t.Fatal(err)
	}
	peerRepo, err := support.NewPostgres(second)
	if err != nil {
		t.Fatal(err)
	}
	shop := "customer-pg-" + time.Now().UTC().Format("20060102150405.000000000")
	err = repo.Within(ctx, shop, func(tx support.Tx) error {
		return tx.Put("conversations", "customer-conversation", support.Conversation{ID: "customer-conversation", ShopID: shop, Buyer: store.Account{Kind: "personal", ID: 101}, Seller: store.Account{Kind: "personal", ID: 202}, CreatedAt: time.Now().UTC()})
	})
	if err != nil {
		t.Fatal(err)
	}
	key := []byte(strings.Repeat("k", 32))
	makeService := func(repo *support.Postgres) *support.Service {
		s, err := support.New(repo, customerPGAuthority{}, customerPGDirectory{})
		if err != nil {
			t.Fatal(err)
		}
		s, err = s.WithCustomers(customerPGProjection{}, key)
		if err != nil {
			t.Fatal(err)
		}
		return s
	}
	a, b := makeService(repo), makeService(peerRepo)
	// Use a separate buyer namespace each owned fixture; a prior invocation may
	// already have a note, so read its actual revision before the first update.
	rows, err := a.ListCustomersWeb(ctx, fixtureCredential(202), 202, "", 0, 30)
	if err != nil {
		t.Fatal(err)
	}
	revision := rows[0].Revision
	if err = a.SaveCustomerWeb(ctx, fixtureCredential(202), 202, 101, "SYNTHETIC_PRIVATE_PG_NOTE", []string{"private-tag"}, revision); err != nil {
		t.Fatal(err)
	}
	revision++
	var success atomic.Int64
	var wg sync.WaitGroup
	for i := 0; i < 16; i++ {
		wg.Add(1)
		go func(i int) {
			defer wg.Done()
			service := a
			if i%2 == 1 {
				service = b
			}
			err := service.SaveCustomerWeb(ctx, fixtureCredential(202), 202, 101, "concurrent committed", nil, revision)
			if err == nil {
				success.Add(1)
			} else if !errors.Is(err, store.ErrConflict) {
				t.Error(err)
			}
		}(i)
	}
	wg.Wait()
	if success.Load() != 1 {
		t.Fatal("cross-pool CAS", success.Load())
	}
	restarted := makeService(peerRepo)
	rows, err = restarted.ListCustomersWeb(ctx, fixtureCredential(202), 202, "", 0, 30)
	if err != nil || rows[0].Revision != revision+1 || rows[0].Note != "concurrent committed" {
		t.Fatal(rows, err)
	}
	var plaintext int
	if err = first.QueryRowContext(ctx, `SELECT count(*) FROM lmm_support.commands WHERE body::text LIKE '%SYNTHETIC_PRIVATE_PG_NOTE%' OR body::text LIKE '%concurrent committed%'`).Scan(&plaintext); err != nil || plaintext != 0 {
		t.Fatal("plaintext persisted", err)
	}
	wrong, err := restarted.WithCustomers(customerPGProjection{}, []byte(strings.Repeat("x", 32)))
	if err != nil {
		t.Fatal(err)
	}
	if _, err = wrong.ListCustomersWeb(ctx, fixtureCredential(202), 202, "", 0, 30); !errors.Is(err, store.ErrUnavailable) {
		t.Fatal("wrong key did not fail", err)
	}
}

// A historical thread has local sequence suffixes and no global counter.
// Exercise the Web read/write paths across independent PostgreSQL pools.
func checkSupportMessages(t *testing.T, first, second *sql.DB) {
	ctx := context.Background()
	check := func(err error) {
		t.Helper()
		if err != nil {
			t.Fatal(err)
		}
	}
	service := func(db *sql.DB) (*support.Postgres, *support.Service) {
		t.Helper()
		repo, err := support.NewPostgres(db)
		check(err)
		s, err := support.New(repo, customerPGAuthority{}, customerPGDirectory{})
		check(err)
		return repo, s
	}
	repo, a := service(first)
	_, b := service(second)
	const shop, legacy, fresh = "support-ci", "legacy", "fresh"
	buyer := store.Account{Kind: "personal", ID: 303}
	seller := store.Account{Kind: "personal", ID: 404}
	buy, sell := fixtureCredential(buyer.ID), fixtureCredential(seller.ID)
	base := time.Unix(1700000000, 0).UTC()
	check(repo.Within(ctx, shop, func(tx support.Tx) error {
		c := support.Conversation{ID: legacy, ShopID: shop, Buyer: buyer, Seller: seller, CreatedAt: base, UpdatedAt: base, Sequence: 2, SellerReadID: 2}
		if err := tx.Put("conversations", legacy, c); err != nil {
			return err
		}
		for _, suffix := range []string{"00000000000000000001", "00000000000000000002"} {
			m := support.Message{ID: legacy + ":" + suffix, ConversationID: legacy, AuthorUserID: buyer.ID, AuthorAccount: buyer, Body: "old", CreatedAt: base}
			if err := tx.Put("messages", m.ID, m); err != nil {
				return err
			}
		}
		later := base.Add(100 * time.Millisecond)
		return tx.Put("conversations", fresh, support.Conversation{ID: fresh, ShopID: shop, Buyer: buyer, Seller: seller, CreatedAt: later, UpdatedAt: later})
	}))
	for offset, id := range []string{fresh, legacy} {
		rows, err := b.ListWeb(ctx, sell, seller.ID, "seller", "open", false, offset, 1)
		check(err)
		if len(rows) != 1 || rows[0].ID != id || rows[0].UnreadCount != 0 {
			t.Fatalf("offset %d: %+v", offset, rows)
		}
	}
	relations, err := repo.CustomerRelationships(ctx, seller.ID)
	check(err)
	if len(relations) != 1 || relations[0].ConversationID != fresh {
		t.Fatalf("latest conversation: %+v", relations)
	}
	msg, err := a.SendWeb(ctx, buy, buyer.ID, legacy, "message-one", "new")
	check(err)
	again, err := b.SendWeb(ctx, buy, buyer.ID, legacy, "message-one", "new")
	check(err)
	if msg.ID <= 2 || msg != again {
		t.Fatalf("message ID regressed or replay duplicated: %+v %+v", msg, again)
	}
	rows, err := b.ListWeb(ctx, sell, seller.ID, "seller", "open", true, 0, 30)
	check(err)
	if len(rows) != 1 || rows[0].ID != legacy || rows[0].UnreadCount != 1 || rows[0].LastMessageID != msg.ID {
		t.Fatalf("unread after delivery: %+v", rows)
	}
	newest, err := b.HistoryWeb(ctx, sell, seller.ID, legacy, 0, 1)
	check(err)
	if !newest.HasMore || len(newest.Items) != 1 || newest.Items[0] != msg {
		t.Fatalf("newest: %+v", newest)
	}
	older, err := a.HistoryWeb(ctx, sell, seller.ID, legacy, msg.ID, 2)
	check(err)
	if older.HasMore || len(older.Items) != 2 || older.Items[0].ID != 1 || older.Items[1].ID != 2 {
		t.Fatalf("older: %+v", older)
	}
	check(b.MarkReadWeb(ctx, sell, seller.ID, legacy, msg.ID))
	check(a.MarkReadWeb(ctx, sell, seller.ID, legacy, 1))
	rows, err = a.ListWeb(ctx, sell, seller.ID, "seller", "", true, 0, 30)
	check(err)
	if len(rows) != 0 {
		t.Fatalf("late receipt regressed: %+v", rows)
	}
	next, err := b.SendWeb(ctx, buy, buyer.ID, fresh, "message-two", "another")
	check(err)
	if next.ID <= msg.ID {
		t.Fatalf("global counter regressed: %d <= %d", next.ID, msg.ID)
	}
	if err = a.MarkReadWeb(ctx, sell, seller.ID, legacy, next.ID); !errors.Is(err, store.ErrInvalid) {
		t.Fatalf("other conversation receipt: %v", err)
	}

	// Put a read thread ahead of a thread with two unread messages. A
	// seller's own reply is unread only for the buyer.
	_, err = a.SendWeb(ctx, buy, buyer.ID, fresh, "message-three", "third")
	check(err)
	reply, err := b.SendWeb(ctx, sell, seller.ID, legacy, "reply-one", "reply")
	check(err)
	for _, tc := range []struct {
		role   string
		unread bool
		offset int
		id     string
		count  int64
	}{
		{"seller", false, 0, legacy, 0},
		{"seller", false, 1, fresh, 2},
		{"seller", true, 0, fresh, 2},
		{"seller", true, 1, "", 0},
		{"buyer", true, 0, legacy, 1},
		{"buyer", true, 1, "", 0},
	} {
		token, actor := sell, seller.ID
		if tc.role == "buyer" {
			token, actor = buy, buyer.ID
		}
		page, err := a.ListWeb(ctx, token, actor, tc.role, "open", tc.unread, tc.offset, 1)
		check(err)
		if tc.id == "" && len(page) == 0 {
			continue
		}
		if len(page) != 1 || page[0].ID != tc.id || page[0].UnreadCount != tc.count {
			t.Fatalf("page %+v: %+v", tc, page)
		}
	}
	check(a.MarkReadWeb(ctx, buy, buyer.ID, legacy, reply.ID))
	rows, err = b.ListWeb(ctx, buy, buyer.ID, "buyer", "", true, 0, 1)
	check(err)
	if len(rows) != 0 {
		t.Fatalf("expected empty buyer inbox after reading reply: %+v", rows)
	}
}
