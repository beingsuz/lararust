update settings set value = '1' where key = 'credits_enabled';
insert into extensions (id, name, extension, type, enabled, created_at, updated_at) values (1, 'PayPal', 'PayPal_IPN', 'gateway', 1, '2026-01-01 00:00:00', '2026-01-01 00:00:00');
insert into settings (key, value, type, settingable_type, settingable_id, created_at, updated_at) values
 ('email', 'pay@example.test', 'string', 'App\Models\Gateway', 1, '2026-01-01 00:00:00', '2026-01-01 00:00:00'),
 ('test_mode', '1', 'boolean', 'App\Models\Gateway', 1, '2026-01-01 00:00:00', '2026-01-01 00:00:00');
insert into credits (user_id, currency_code, amount, created_at, updated_at) values (2, 'USD', 290, '2026-01-01 00:00:00', '2026-01-01 00:00:00');
