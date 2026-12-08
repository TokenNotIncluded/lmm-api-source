//! Core94 source-preserving sales credit acceptance in SQLx-owned PostgreSQL.
//! Seed sales through the real GitStore quote/authorize/complete path. Exercise
//! the real post_ledger function through the restricted runtime role; do not
//! synthesize balances or replace the ledger with a model.
use super::*;
use lmm_core::billing::ledger::Rejection;

fn units(value: i64) -> Credits {
    Credits::try_from(value).unwrap()
}

// Ordinary cash, sales credit, ordinary reserve, sales reserve, debt.
async fn position(f: &Fixture, account: i64) -> [i64; 5] {
    let rows: Vec<(String, i64)> = sqlx::query_as(
        "SELECT a.bucket,b.balance_units FROM core_billing.ledger_accounts a \
         JOIN core_billing.balance_state b ON b.ledger_account_id=a.id \
         WHERE a.owner_account_id=$1",
    )
    .bind(account)
    .fetch_all(&f.owner)
    .await
    .unwrap();
    let values: BTreeMap<_, _> = rows.into_iter().collect();
    [
        "wallet",
        "sales_credit",
        "reserved",
        "sales_reserved",
        "debt",
    ]
    .map(|bucket| {
        *values
            .get(bucket)
            .unwrap_or_else(|| panic!("missing {bucket}"))
    })
}

async fn delta(f: &Fixture, journal: i64, account: i64, bucket: &str) -> i64 {
    sqlx::query_scalar(
        "SELECT COALESCE(sum(e.delta_units),0)::bigint \
         FROM core_billing.ledger_entries e \
         JOIN core_billing.ledger_accounts a ON a.id=e.ledger_account_id \
         WHERE e.journal_id=$1 AND a.owner_account_id=$2 AND a.bucket=$3",
    )
    .bind(journal)
    .bind(account)
    .bind(bucket)
    .fetch_one(&f.owner)
    .await
    .unwrap()
}

async fn apply(f: &Fixture, scope: &str, key: &str, action: Action) -> Outcome {
    Ledger::from_pool(f.runtime.pool.clone())
        .execute(&Request {
            scope: scope.into(),
            operation_key: key.into(),
            actor_user_id: None,
            reason: "Synthetic Core94 source-preserving acceptance".into(),
            action,
        })
        .await
        .unwrap()
}

fn posted(outcome: &Outcome) -> i64 {
    match outcome {
        Outcome::Posted {
            journal_id,
            entries,
        } => {
            assert_eq!(
                entries
                    .iter()
                    .map(|e| i128::from(e.delta_units))
                    .sum::<i128>(),
                0
            );
            *journal_id
        }
        other => panic!("expected durable posting, got {other:?}"),
    }
}

fn insufficient(outcome: Outcome) {
    assert_eq!(
        outcome,
        Outcome::Rejected {
            code: Rejection::InsufficientFunds
        }
    );
}

async fn earn(f: &Fixture, id: u64, amount: i64) {
    let order = quoted(f, id, "balance", amount).await;
    let payment = f.store.authorize(&f.buyer, &wire(&order)).await.unwrap();
    assert_eq!(payment.outcome, "succeeded");
    assert_eq!(complete(f, &order, &payment).await.outcome, "succeeded");
}

#[sqlx::test(migrations = false)]
async fn real_sale_net_is_restricted_and_ordinary_fee_is_not_reissued_on_replay(pool: PgPool) {
    let f = fixture(pool, 1000, 40, 500).await;
    let order = quoted(&f, 101, "balance", 201).await;
    let payment = f.store.authorize(&f.buyer, &wire(&order)).await.unwrap();
    let (left, right) = tokio::join!(
        complete(&f, &order, &payment),
        complete(&f, &order, &payment)
    );
    assert_eq!(left, right);
    let journal: i64 = left
        .reference
        .strip_prefix("gitstore:journal:")
        .unwrap()
        .parse()
        .unwrap();
    assert_eq!(position(&f, f.buyer_account).await, [799, 0, 0, 0, 0]);
    assert_eq!(position(&f, f.seller_account).await, [40, 191, 0, 0, 0]);
    assert_eq!(position(&f, f.platform_account).await, [10, 0, 0, 0, 0]);
    assert_eq!(
        delta(&f, journal, f.seller_account, "sales_credit").await,
        191
    );
    assert_eq!(delta(&f, journal, f.seller_account, "wallet").await, 0);
    assert_eq!(delta(&f, journal, f.platform_account, "wallet").await, 10);
    assert_eq!(posts(&f).await, 2);
    assert_eq!(complete(&f, &order, &payment).await, left);
    assert_eq!(posts(&f).await, 2);
    balanced(&f).await;
    f.runtime.cleanup().await;
}

#[sqlx::test(migrations = false)]
async fn each_supported_consumption_scope_uses_sales_before_ordinary_credit(pool: PgPool) {
    let f = fixture(pool, 10_000, 60, 0).await;
    for (index, scope) in [
        "core-charging",
        "core-subscription-wallet",
        "core-gitstore",
        "core-commerce",
        "core-tool-market",
        "core-tool-market-credit",
        "core-bounty",
    ]
    .into_iter()
    .enumerate()
    {
        earn(&f, 200 + index as u64, 100).await;
        let first = apply(
            &f,
            scope,
            "sales-first",
            Action::Charge {
                account_id: f.seller_account,
                amount_units: units(80),
            },
        )
        .await;
        let first_journal = posted(&first);
        assert_eq!(
            position(&f, f.seller_account).await,
            [60, 20, 0, 0, 0],
            "{scope}"
        );
        assert_eq!(
            delta(&f, first_journal, f.seller_account, "sales_credit").await,
            -80
        );
        assert_eq!(
            delta(&f, first_journal, f.seller_account, "wallet").await,
            0
        );
        let mixed = apply(
            &f,
            scope,
            "sales-then-ordinary",
            Action::Charge {
                account_id: f.seller_account,
                amount_units: units(50),
            },
        )
        .await;
        let mixed_journal = posted(&mixed);
        assert_eq!(
            position(&f, f.seller_account).await,
            [30, 0, 0, 0, 0],
            "{scope}"
        );
        assert_eq!(
            delta(&f, mixed_journal, f.seller_account, "sales_credit").await,
            -20
        );
        assert_eq!(
            delta(&f, mixed_journal, f.seller_account, "wallet").await,
            -30
        );
        fund(
            &f.ledger,
            f.seller_account,
            30,
            &format!("ordinary-{index}"),
        )
        .await;
    }
    balanced(&f).await;
    f.runtime.cleanup().await;
}

#[sqlx::test(migrations = false)]
async fn mixed_capture_partial_refunds_and_charge_reversal_keep_original_sources(pool: PgPool) {
    let f = fixture(pool, 1000, 100, 0).await;
    earn(&f, 301, 100).await;
    let reserve = apply(
        &f,
        "core-charging",
        "mixed-reserve",
        Action::Reserve {
            account_id: f.seller_account,
            amount_units: units(160),
        },
    )
    .await;
    assert_eq!(position(&f, f.seller_account).await, [40, 0, 60, 100, 0]);
    let capture = apply(
        &f,
        "core-charging",
        "mixed-capture",
        Action::Capture {
            reservation_journal_id: posted(&reserve),
            amount_units: units(130),
        },
    )
    .await;
    let capture_id = posted(&capture);
    assert_eq!(position(&f, f.seller_account).await, [70, 0, 0, 0, 0]);
    assert_eq!(
        apply(
            &f,
            "core-charging",
            "mixed-capture",
            Action::Capture {
                reservation_journal_id: posted(&reserve),
                amount_units: units(130),
            }
        )
        .await,
        capture
    );
    let first = apply(
        &f,
        "core-charging",
        "mixed-refund-a",
        Action::Refund {
            journal_id: capture_id,
            amount_units: units(80),
        },
    )
    .await;
    posted(&first);
    let intermediate = position(&f, f.seller_account).await;
    assert_eq!(intermediate[0] + intermediate[1], 150);
    // Of 130 actually captured, only 30 was ordinary. No partial-refund order
    // may turn the other 100 into ordinary money; either typed ordering is valid.
    assert!((70..=100).contains(&intermediate[0]));
    assert!((50..=80).contains(&intermediate[1]));
    assert_eq!(&intermediate[2..], &[0, 0, 0]);
    let second = apply(
        &f,
        "core-charging",
        "mixed-refund-b",
        Action::Refund {
            journal_id: capture_id,
            amount_units: units(50),
        },
    )
    .await;
    posted(&second);
    assert_eq!(position(&f, f.seller_account).await, [100, 100, 0, 0, 0]);
    assert_eq!(
        apply(
            &f,
            "core-charging",
            "mixed-refund-a",
            Action::Refund {
                journal_id: capture_id,
                amount_units: units(80),
            }
        )
        .await,
        first
    );
    assert_eq!(
        apply(
            &f,
            "core-charging",
            "mixed-refund-b",
            Action::Refund {
                journal_id: capture_id,
                amount_units: units(50),
            }
        )
        .await,
        second
    );
    assert_eq!(position(&f, f.seller_account).await, [100, 100, 0, 0, 0]);
    assert_eq!(
        apply(
            &f,
            "core-charging",
            "over-refund",
            Action::Refund {
                journal_id: capture_id,
                amount_units: units(1),
            }
        )
        .await,
        Outcome::Rejected {
            code: Rejection::ExceedsRemaining
        }
    );
    let charge = apply(
        &f,
        "core-charging",
        "reversible-charge",
        Action::Charge {
            account_id: f.seller_account,
            amount_units: units(60),
        },
    )
    .await;
    assert_eq!(position(&f, f.seller_account).await, [100, 40, 0, 0, 0]);
    posted(
        &apply(
            &f,
            "core-charging",
            "reverse-charge",
            Action::Reverse {
                journal_id: posted(&charge),
            },
        )
        .await,
    );
    assert_eq!(position(&f, f.seller_account).await, [100, 100, 0, 0, 0]);
    balanced(&f).await;
    f.runtime.cleanup().await;
}

#[sqlx::test(migrations = false)]
async fn release_zero_capture_and_unused_sales_return_the_original_buckets(pool: PgPool) {
    let f = fixture(pool, 1000, 80, 0).await;
    earn(&f, 401, 100).await;
    for (index, amount) in [None, Some(0), Some(50)].into_iter().enumerate() {
        let reserve = apply(
            &f,
            "core-subscription-wallet",
            &format!("reserve-{index}"),
            Action::Reserve {
                account_id: f.seller_account,
                amount_units: units(150),
            },
        )
        .await;
        assert_eq!(position(&f, f.seller_account).await, [30, 0, 50, 100, 0]);
        let action = match amount {
            None => Action::Release {
                reservation_journal_id: posted(&reserve),
            },
            Some(value) => Action::Capture {
                reservation_journal_id: posted(&reserve),
                amount_units: units(value),
            },
        };
        let key = format!("terminal-{index}");
        let terminal = apply(&f, "core-subscription-wallet", &key, action.clone()).await;
        posted(&terminal);
        assert_eq!(
            apply(&f, "core-subscription-wallet", &key, action).await,
            terminal
        );
        assert_eq!(
            position(&f, f.seller_account).await,
            [80, 100 - amount.unwrap_or(0), 0, 0, 0]
        );
        if amount == Some(50) {
            posted(
                &apply(
                    &f,
                    "core-subscription-wallet",
                    "refund-partial-capture",
                    Action::Refund {
                        journal_id: posted(&terminal),
                        amount_units: units(50),
                    },
                )
                .await,
            );
            assert_eq!(position(&f, f.seller_account).await, [80, 100, 0, 0, 0]);
        }
    }
    balanced(&f).await;
    f.runtime.cleanup().await;
}

#[sqlx::test(migrations = false)]
async fn transfer_and_wallet_transfer_reservations_use_only_ordinary_credit(pool: PgPool) {
    let f = fixture(pool, 1000, 30, 0).await;
    earn(&f, 501, 100).await;
    // A consumption scope must not turn the Transfer action into consumption.
    insufficient(
        apply(
            &f,
            "core-charging",
            "not-a-consumption",
            Action::Transfer {
                from_account_id: f.seller_account,
                to_account_id: f.buyer_account,
                amount_units: units(31),
            },
        )
        .await,
    );
    for scope in ["core-wallet-transfer", "payments", "unrecognized-consumer"] {
        insufficient(
            apply(
                &f,
                scope,
                "ordinary-only-reserve",
                Action::Reserve {
                    account_id: f.seller_account,
                    amount_units: units(31),
                },
            )
            .await,
        );
    }
    assert_eq!(position(&f, f.seller_account).await, [30, 100, 0, 0, 0]);
    posted(
        &apply(
            &f,
            "core-wallet-transfer",
            "ordinary-transfer",
            Action::Transfer {
                from_account_id: f.seller_account,
                to_account_id: f.buyer_account,
                amount_units: units(20),
            },
        )
        .await,
    );
    let hold = apply(
        &f,
        "core-wallet-transfer",
        "ordinary-link",
        Action::Reserve {
            account_id: f.seller_account,
            amount_units: units(10),
        },
    )
    .await;
    assert_eq!(position(&f, f.seller_account).await, [0, 100, 10, 0, 0]);
    posted(
        &apply(
            &f,
            "core-wallet-transfer",
            "ordinary-claim",
            Action::CommerceCapture {
                reservation_journal_id: posted(&hold),
                destination_account_id: f.buyer_account,
                amount_units: units(10),
            },
        )
        .await,
    );
    assert_eq!(position(&f, f.seller_account).await, [0, 100, 0, 0, 0]);
    assert_eq!(position(&f, f.buyer_account).await, [930, 0, 0, 0, 0]);
    insufficient(
        apply(
            &f,
            "core-wallet-transfer",
            "no-ordinary-left",
            Action::Transfer {
                from_account_id: f.seller_account,
                to_account_id: f.buyer_account,
                amount_units: units(1),
            },
        )
        .await,
    );
    balanced(&f).await;
    f.runtime.cleanup().await;
}

#[sqlx::test(migrations = false)]
async fn commerce_recipient_and_full_refund_preserve_the_buyers_restricted_component(pool: PgPool) {
    let f = fixture(pool, 1000, 60, 0).await;
    earn(&f, 601, 100).await;
    let reserve = apply(
        &f,
        "core-commerce",
        "mixed-commerce-hold",
        Action::Reserve {
            account_id: f.seller_account,
            amount_units: units(140),
        },
    )
    .await;
    let capture = apply(
        &f,
        "core-commerce",
        "mixed-commerce-capture",
        Action::CommerceCapture {
            reservation_journal_id: posted(&reserve),
            destination_account_id: f.platform_account,
            amount_units: units(140),
        },
    )
    .await;
    assert_eq!(position(&f, f.seller_account).await, [20, 0, 0, 0, 0]);
    assert_eq!(position(&f, f.platform_account).await, [40, 100, 0, 0, 0]);
    insufficient(
        apply(
            &f,
            "core-wallet-transfer",
            "received-sales-are-not-cash",
            Action::Transfer {
                from_account_id: f.platform_account,
                to_account_id: f.buyer_account,
                amount_units: units(41),
            },
        )
        .await,
    );
    // Spend the recipient's 40 ordinary units, then give it more restricted
    // income. A refund cannot substitute that income for its missing ordinary
    // component, even though the recipient's total balance exceeds the refund.
    posted(
        &apply(
            &f,
            "core-wallet-transfer",
            "spend-recipient-cash",
            Action::Transfer {
                from_account_id: f.platform_account,
                to_account_id: f.buyer_account,
                amount_units: units(40),
            },
        )
        .await,
    );
    earn(&f, 602, 50).await;
    let extra_hold = apply(
        &f,
        "core-commerce",
        "extra-restricted-hold",
        Action::Reserve {
            account_id: f.seller_account,
            amount_units: units(50),
        },
    )
    .await;
    posted(
        &apply(
            &f,
            "core-commerce",
            "extra-restricted-capture",
            Action::CommerceCapture {
                reservation_journal_id: posted(&extra_hold),
                destination_account_id: f.platform_account,
                amount_units: units(50),
            },
        )
        .await,
    );
    assert_eq!(position(&f, f.platform_account).await, [0, 150, 0, 0, 0]);
    insufficient(
        apply(
            &f,
            "core-commerce",
            "refund-needs-original-cash",
            Action::RefundCommerce {
                journal_id: posted(&capture),
            },
        )
        .await,
    );
    assert_eq!(position(&f, f.platform_account).await, [0, 150, 0, 0, 0]);
    fund(
        &f.ledger,
        f.platform_account,
        40,
        "ordinary-refund-liquidity",
    )
    .await;
    insufficient(
        apply(
            &f,
            "core-commerce",
            "refund-needs-original-cash",
            Action::RefundCommerce {
                journal_id: posted(&capture),
            },
        )
        .await,
    );
    let refund = apply(
        &f,
        "core-commerce",
        "refund-original-sources",
        Action::RefundCommerce {
            journal_id: posted(&capture),
        },
    )
    .await;
    posted(&refund);
    assert_eq!(position(&f, f.seller_account).await, [60, 100, 0, 0, 0]);
    assert_eq!(position(&f, f.platform_account).await, [0, 50, 0, 0, 0]);
    assert_eq!(
        apply(
            &f,
            "core-commerce",
            "refund-original-sources",
            Action::RefundCommerce {
                journal_id: posted(&capture),
            }
        )
        .await,
        refund
    );
    balanced(&f).await;
    f.runtime.cleanup().await;
}

#[sqlx::test(migrations = false)]
async fn fee_first_source_allocation_cannot_cash_out_through_shared_platform_accounts(
    pool: PgPool,
) {
    let f = fixture(pool, 1000, 40, 0).await;
    earn(&f, 701, 100).await;
    let reserve = apply(
        &f,
        "core-tool-market-credit",
        "mixed-split-hold",
        Action::Reserve {
            account_id: f.seller_account,
            amount_units: units(120),
        },
    )
    .await;
    let capture = apply(
        &f,
        "core-tool-market-credit",
        "mixed-split-capture",
        Action::SplitCommerceCapture {
            reservation_journal_id: posted(&reserve),
            seller_account_id: f.buyer_account,
            platform_account_id: f.seller_account,
            amount_units: units(120),
            fee_basis_points: 2500,
        },
    )
    .await;
    let capture_id = posted(&capture);
    // The fee is 30. All of it comes from the 100 restricted units; the
    // remaining seller net is 70 restricted + 20 ordinary. Platform == payer.
    assert_eq!(position(&f, f.seller_account).await, [20, 30, 0, 0, 0]);
    assert_eq!(position(&f, f.buyer_account).await, [920, 70, 0, 0, 0]);
    assert_eq!(
        delta(&f, capture_id, f.seller_account, "sales_credit").await,
        30
    );
    assert_eq!(delta(&f, capture_id, f.seller_account, "wallet").await, 0);
    // All three economic parties may also alias. An all-fee self capture must
    // return the same restricted source instead of changing it into wallet cash.
    let self_hold = apply(
        &f,
        "core-tool-market-credit",
        "self-fee-hold",
        Action::Reserve {
            account_id: f.seller_account,
            amount_units: units(30),
        },
    )
    .await;
    posted(
        &apply(
            &f,
            "core-tool-market-credit",
            "self-fee-capture",
            Action::SplitCommerceCapture {
                reservation_journal_id: posted(&self_hold),
                seller_account_id: f.seller_account,
                platform_account_id: f.seller_account,
                amount_units: units(30),
                fee_basis_points: 10_000,
            },
        )
        .await,
    );
    assert_eq!(position(&f, f.seller_account).await, [20, 30, 0, 0, 0]);
    balanced(&f).await;
    f.runtime.cleanup().await;
}

#[sqlx::test(migrations = false)]
async fn concurrent_reservations_cannot_overspend_sales_and_release_returns_same_source(
    pool: PgPool,
) {
    let f = fixture(pool, 1000, 0, 0).await;
    earn(&f, 801, 100).await;
    let action = Action::Reserve {
        account_id: f.seller_account,
        amount_units: units(80),
    };
    let (left, right) = tokio::join!(
        apply(&f, "core-charging", "concurrent-a", action.clone()),
        apply(&f, "core-charging", "concurrent-b", action),
    );
    let results = [left, right];
    assert_eq!(
        results
            .iter()
            .filter(|r| matches!(r, Outcome::Posted { .. }))
            .count(),
        1
    );
    let winner = results
        .iter()
        .find(|r| matches!(r, Outcome::Posted { .. }))
        .unwrap();
    let loser = results
        .iter()
        .find(|r| matches!(r, Outcome::Rejected { .. }))
        .unwrap();
    insufficient(loser.clone());
    assert_eq!(position(&f, f.seller_account).await, [0, 20, 0, 80, 0]);
    posted(
        &apply(
            &f,
            "core-charging",
            "release-winning-reserve",
            Action::Release {
                reservation_journal_id: posted(winner),
            },
        )
        .await,
    );
    assert_eq!(position(&f, f.seller_account).await, [0, 100, 0, 0, 0]);
    balanced(&f).await;
    f.runtime.cleanup().await;
}
