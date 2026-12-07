-- Run as owner after the explicit Git store component installation/upgrade.
GRANT USAGE ON SCHEMA core_gitstore TO :"runtime_role";
GRANT SELECT,INSERT ON core_gitstore.quotes,core_gitstore.merchant_versions,
    core_gitstore.merchant_heads,core_gitstore.orders,core_gitstore.payment_bases,
    core_gitstore.rejections TO :"runtime_role";
GRANT UPDATE(revision,config_revision,enabled) ON core_gitstore.merchant_heads TO :"runtime_role";
GRANT UPDATE(state,payment_receipt,settlement_receipt,delivery_reference) ON core_gitstore.orders TO :"runtime_role";
REVOKE ALL ON core_meta.git_store_upgrades FROM :"runtime_role";
