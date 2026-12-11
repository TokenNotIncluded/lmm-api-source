package support

import (
	"context"
	"database/sql"
	"encoding/json"
	"errors"
	"time"

	"github.com/TokenNotIncluded/lmm-api/extensions/internal/modules/store"
)

type LocatedConversation struct {
	ShopID       string
	Conversation Conversation
	UnreadCount  int64
}
type LegacyIndex interface {
	FindConversation(context.Context, string) (LocatedConversation, error)
	ListForActor(context.Context, int64, string, string, bool, int, int) ([]LocatedConversation, error)
	MessagesBefore(context.Context, string, string, int64, int) ([]Message, error)
}

// Older messages have only a sequence suffix. History, unread counts and
// read receipts must all use the same cursor, even on mixed histories.
const messageCursorSQL = `COALESCE((m.body->>'numeric_id')::bigint, split_part(m.id, ':', 2)::bigint)`

// Match webConversation's fallback when a historical row has no update time.
const conversationActivitySQL = `COALESCE(NULLIF(c.body->>'updated_at', '0001-01-01T00:00:00Z'), c.body->>'created_at')::timestamptz`

// CustomerRelationships reads only this extension's seller-bound conversations.
// A hard bound fails explicitly rather than returning a truncated customer list.
func (p *Postgres) CustomerRelationships(ctx context.Context, seller int64) ([]CustomerRelationship, error) {
	if seller <= 0 {
		return nil, store.ErrInvalid
	}
	ctx, cancel := context.WithTimeout(ctx, 3*time.Second)
	defer cancel()
	const query = `
		SELECT DISTINCT ON ((c.body->'buyer'->>'id')::bigint)
			(c.body->'buyer'->>'id')::bigint AS buyer_id, c.id
		FROM lmm_support.conversations c
		WHERE c.body->'seller'->>'kind' = 'personal'
		  AND (c.body->'seller'->>'id')::bigint = $1
		  AND c.body->'buyer'->>'kind' = 'personal'
		  AND (c.body->'buyer'->>'id')::bigint <> $1
		ORDER BY buyer_id, ` + conversationActivitySQL + ` DESC, c.id DESC
		LIMIT 5001`
	rows, err := p.db.QueryContext(ctx, query, seller)
	if err != nil {
		return nil, err
	}
	defer rows.Close()
	out := []CustomerRelationship{}
	for rows.Next() {
		var row CustomerRelationship
		if err = rows.Scan(&row.BuyerID, &row.ConversationID); err != nil {
			return nil, err
		}
		out = append(out, row)
	}
	if len(out) > 5000 {
		return nil, store.ErrUnavailable
	}
	return out, rows.Err()
}

func (t *postgresTx) RateLimitTime() (int64, error) {
	var now int64
	err := t.tx.QueryRowContext(t.ctx, `SELECT floor(extract(epoch from clock_timestamp())*1000)::bigint`).Scan(&now)
	return now, err
}

// NextMessageID is a global, durable sequence in this extension's existing
// JSONB command table. Allocation participates in the same message transaction;
// no PostgreSQL sequence or core/schema change is needed.
func (t *postgresTx) NextMessageID(minimum int64) (int64, error) {
	var n int64
	err := t.tx.QueryRowContext(t.ctx, `INSERT INTO lmm_support.commands AS counter(shop_id,id,body)
		VALUES ('@compat','message-sequence',jsonb_build_object('value',$1::bigint))
		ON CONFLICT(shop_id,id) DO UPDATE
		SET body=jsonb_build_object('value',GREATEST((counter.body->>'value')::bigint+1,$1::bigint))
		WHERE (counter.body->>'value')::bigint < 9223372036854775807
		RETURNING (body->>'value')::bigint`, minimum).Scan(&n)
	if errors.Is(err, sql.ErrNoRows) {
		return 0, store.ErrConflict
	}
	return n, err
}

func (p *Postgres) FindConversation(ctx context.Context, id string) (LocatedConversation, error) {
	if !store.Text(id, 128) {
		return LocatedConversation{}, store.ErrInvalid
	}
	ctx, cancel := context.WithTimeout(ctx, 3*time.Second)
	defer cancel()
	rows, err := p.db.QueryContext(ctx, `SELECT shop_id,body FROM lmm_support.conversations WHERE id=$1 LIMIT 2`, id)
	if err != nil {
		return LocatedConversation{}, err
	}
	defer rows.Close()
	var out LocatedConversation
	count := 0
	for rows.Next() {
		count++
		var body []byte
		if err = rows.Scan(&out.ShopID, &body); err != nil {
			return out, err
		}
		if err = json.Unmarshal(body, &out.Conversation); err != nil {
			return out, err
		}
	}
	if err = rows.Err(); err != nil {
		return out, err
	}
	if count == 0 {
		return out, store.ErrNotFound
	}
	if count != 1 {
		return out, store.ErrConflict
	}
	return out, nil
}

// Keep the conversations ordered before looking up messages. For a normal
// page, count only its rows. For unread-only pages, filter the count first
// so read conversations never consume an offset or a page slot.
func conversationListSQL(unreadOnly bool) string {
	const conversations = `
		SELECT c.shop_id, c.id, c.body, ` + conversationActivitySQL + ` AS activity
		FROM lmm_support.conversations c
		WHERE c.body->$2::text->>'kind' = 'personal'
		  AND (c.body->$2::text->>'id')::bigint = $1
		  AND ($3 = '' OR COALESCE((c.body->>'closed')::boolean, false) = ($3 = 'resolved'))
		ORDER BY activity DESC, c.id DESC`
	const counts = `
		CROSS JOIN LATERAL (
			SELECT count(*) AS unread_count
			FROM lmm_support.messages m
			WHERE m.shop_id = c.shop_id
			  AND m.body->>'conversation_id' = c.id
			  AND (m.body->>'author_user_id')::bigint <> $1
			  AND ` + messageCursorSQL + ` > COALESCE((c.body->>($2::text || '_read_id'))::bigint, 0)
		) AS unread`
	const page = ` OFFSET $4 LIMIT $5`
	const order = ` ORDER BY c.activity DESC, c.id DESC`
	if unreadOnly {
		return `SELECT c.shop_id, c.body, unread.unread_count
			FROM (` + conversations + `) c` + counts + `
			WHERE unread.unread_count > 0` + order + page
	}
	return `SELECT c.shop_id, c.body, unread.unread_count
		FROM (` + conversations + page + `) c` + counts + order
}

func (p *Postgres) ListForActor(ctx context.Context, actor int64, role, status string, unread bool, offset, limit int) ([]LocatedConversation, error) {
	if (role != "buyer" && role != "seller") || (status != "" && status != "open" && status != "resolved") {
		return nil, store.ErrInvalid
	}
	ctx, cancel := context.WithTimeout(ctx, 3*time.Second)
	defer cancel()
	rows, err := p.db.QueryContext(ctx, conversationListSQL(unread), actor, role, status, offset, limit)
	if err != nil {
		return nil, err
	}
	defer rows.Close()
	out := []LocatedConversation{}
	for rows.Next() {
		var v LocatedConversation
		var body []byte
		if err = rows.Scan(&v.ShopID, &body, &v.UnreadCount); err != nil {
			return nil, err
		}
		if err = json.Unmarshal(body, &v.Conversation); err != nil {
			return nil, err
		}
		out = append(out, v)
	}
	return out, rows.Err()
}

func (t *postgresTx) MessageExists(conversation string, id int64) (bool, error) {
	var found bool
	const query = `
		SELECT EXISTS (
			SELECT 1 FROM lmm_support.messages m
			WHERE m.shop_id = $1 AND m.body->>'conversation_id' = $2
			  AND ` + messageCursorSQL + ` = $3
		)`
	err := t.tx.QueryRowContext(t.ctx, query, t.shop, conversation, id).Scan(&found)
	return found, err
}

func (p *Postgres) MessagesBefore(ctx context.Context, shop, id string, before int64, limit int) ([]Message, error) {
	ctx, cancel := context.WithTimeout(ctx, 3*time.Second)
	defer cancel()
	const query = `
		SELECT m.body FROM lmm_support.messages m
		WHERE m.shop_id = $1 AND m.body->>'conversation_id' = $2
		  AND ($3::bigint = 0 OR ` + messageCursorSQL + ` < $3)
		ORDER BY ` + messageCursorSQL + ` DESC
		LIMIT $4`
	rows, err := p.db.QueryContext(ctx, query, shop, id, before, limit)
	if err != nil {
		return nil, err
	}
	defer rows.Close()
	out := []Message{}
	for rows.Next() {
		var v Message
		var body []byte
		if err = rows.Scan(&body); err != nil {
			return nil, err
		}
		if err = json.Unmarshal(body, &v); err != nil {
			return nil, err
		}
		out = append(out, v)
	}
	return out, rows.Err()
}
