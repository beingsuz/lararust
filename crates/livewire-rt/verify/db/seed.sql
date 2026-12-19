insert into services (status, product_id, user_id, currency_code, quantity, price, plan_id, expires_at, created_at, updated_at, label) values
 ('active', 2, 2, 'USD', 1, 9.99, 2, '2027-03-15 00:00:00', '2026-01-10 10:00:00', '2026-01-10 10:00:00', 'web box'),
 ('pending', 1, 2, 'USD', 1, 0, 1, null, '2026-02-10 10:00:00', '2026-02-10 10:00:00', null),
 ('cancelled', 2, 2, 'USD', 1, 9.99, 2, '2026-05-01 00:00:00', '2026-03-10 10:00:00', '2026-03-10 10:00:00', null),
 ('suspended', 2, 2, 'USD', 1, 9.99, 2, '2027-01-20 00:00:00', '2026-04-10 10:00:00', '2026-04-10 10:00:00', null);
insert into tickets (subject, status, priority, department, user_id, created_at, updated_at) values
 ('Cannot reach server', 'open', 'high', null, 2, '2026-06-01 09:00:00', '2026-06-01 09:00:00'),
 ('Billing question', 'replied', 'normal', null, 2, '2026-06-02 09:00:00', '2026-06-02 09:00:00'),
 ('Old issue', 'closed', 'low', null, 2, '2026-05-02 09:00:00', '2026-05-02 09:00:00');
insert into ticket_messages (ticket_id, user_id, message, created_at, updated_at) select id, 2, 'First message for ' || subject, created_at, created_at from tickets where user_id = 2;
insert into notifications (user_id, title, body, url, read_at, created_at, updated_at) values
 (2, 'Invoice created', 'A new invoice is ready', '/invoices', null, '2026-06-03 10:00:00', '2026-06-03 10:00:00'),
 (2, 'Service active', 'Your service is active', null, null, '2026-06-04 10:00:00', '2026-06-04 10:00:00'),
 (2, 'Welcome', 'Welcome aboard', null, '2026-06-01 10:00:00', '2026-06-01 10:00:00', '2026-06-01 10:00:00');
insert into custom_properties (id, name, description, key, type, model, validation, allowed_values, non_editable, required, show_on_invoice) values
 (1, 'Phone number', null, 'phone', 'string', 'App\Models\User', 'max:20', null, 0, 1, 0),
 (2, 'Company', null, 'company', 'string', 'App\Models\User', 'nullable|max:10', null, 0, 0, 0),
 (3, 'Team size', null, 'size', 'select', 'App\Models\User', null, '["small","large"]', 0, 0, 0);
insert into properties (custom_property_id, name, key, value, model_type, model_id, created_at, updated_at) values
 (2, 'Company', 'company', 'Acme', 'App\Models\User', 2, '2026-01-01 00:00:00', '2026-01-01 00:00:00');
insert into settings (key, value, type, created_at, updated_at) values ('tos', 'https://example.test/tos', 'string', '2026-01-01 00:00:00', '2026-01-01 00:00:00');
