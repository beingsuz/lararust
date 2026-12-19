insert into coupons (id, code, type, value, recurring, max_uses, max_uses_per_user, starts_at, expires_at, applies_to, created_at, updated_at) values (9, 'SAVE10', 'percentage', 10, null, null, null, null, null, 'all', '2026-01-01 00:00:00', '2026-01-01 00:00:00');
update products set allow_quantity='combined', stock=10 where id=2;
insert into carts (id, ulid, user_id, coupon_id, currency_code, created_at, updated_at) values (50, '01J00000000000000000000001', null, null, 'USD', '2026-06-01 10:00:00', '2026-06-01 10:00:00');
insert into cart_items (id, cart_id, product_id, plan_id, config_options, checkout_config, quantity, created_at, updated_at) values (1, 50, 2, 2, '[]', '[]', 1, '2026-06-01 10:00:00', '2026-06-01 10:00:00');
