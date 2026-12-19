update settings set value = '0' where key = 'mail_disable';
update settings set value = '1' where key = 'mail_must_verify';
insert into users (first_name, last_name, email, email_verified_at, password, created_at, updated_at) select 'Carol', 'Unverified', 'carol@example.test', null, password, created_at, updated_at from users where id = 2;
