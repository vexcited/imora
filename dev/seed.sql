-- local development data. every account uses the password "password".
insert into cluster_group (id) values ('00000000-0000-4000-8000-000000000001'), ('00000000-0000-4000-8000-000000000002');

insert into "user" (id, email, name, password, "isAdmin", "shouldChangePassword", "clusterGroupId", "storageLabel")
values
  ('00000000-0000-4000-a000-000000000001', 'admin@imora.local', 'Admin', '$2b$10$ys9Mhnl893X1KFgE6l.sX.1eKPjWbU.fNn1kzo80xls8d2ifxKMpm', true, false, '00000000-0000-4000-8000-000000000001', 'admin'),
  ('00000000-0000-4000-a000-000000000002', 'user@imora.local', 'User', '$2b$10$ys9Mhnl893X1KFgE6l.sX.1eKPjWbU.fNn1kzo80xls8d2ifxKMpm', false, false, '00000000-0000-4000-8000-000000000002', null);

insert into user_metadata ("userId", key, value) values ('00000000-0000-4000-a000-000000000001', 'onboarding', '{"isOnboarded": true}');

insert into system_metadata (key, value) values
  ('admin-onboarding', '{"isOnboarded": true}'),
  ('system-config', '{
    "server": {"externalDomain": "http://localhost:5173", "loginPageMessage": "local imora instance."},
    "passwordLogin": {"enabled": true},
    "oauth": {
      "enabled": true,
      "issuerUrl": "http://localhost:9999",
      "clientId": "imora-dev",
      "clientSecret": "imora-dev-secret",
      "buttonText": "Login with Mock OIDC",
      "autoLaunch": false,
      "allowInsecureRequests": true
    }
  }');
