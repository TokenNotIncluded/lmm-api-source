// Copyright (C) 2026 LIghtJUNction. AGPL-3.0-or-later.
package acquisition

import (
	"net/http"
	"net/url"
	"strconv"
)

// All acquisition filters are scalar. URL.Query silently drops malformed pairs,
// which can broaden a filtered report or export.
func filters(r *http.Request) (url.Values, error) {
	q, err := url.ParseQuery(r.URL.RawQuery)
	if err != nil {
		return nil, ErrInvalid
	}
	for _, values := range q {
		if len(values) != 1 {
			return nil, ErrInvalid
		}
	}
	return q, nil
}

func reportQuery(r *http.Request) (url.Values, int64, int64, error) {
	q, err := filters(r)
	from, e1 := strconv.ParseInt(q.Get("from"), 10, 64)
	to, e2 := strconv.ParseInt(q.Get("to"), 10, 64)
	if err != nil || e1 != nil || e2 != nil || from <= 0 || to <= from || to-from > 366*daySeconds {
		return nil, 0, 0, ErrInvalid
	}
	return q, from, to, nil
}

func positiveParam(q url.Values, key string, fallback, maxValue int) (int, error) {
	if !q.Has(key) {
		return fallback, nil
	}
	n, err := strconv.Atoi(q.Get(key))
	if err != nil || n < 1 || n > maxValue {
		return 0, ErrInvalid
	}
	return n, nil
}
