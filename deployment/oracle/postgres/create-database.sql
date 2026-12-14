-- Run once as the postgres superuser:
--   sudo -u postgres psql -v ON_ERROR_STOP=1 \
--        -v app_password="'<long random password>'" \
--        -f deployment/oracle/postgres/create-database.sql
--
-- One application role, least privilege for a single-application database:
-- no superuser, cannot create roles or databases, owns only its own
-- database (it must run the embedded migrations at startup, which create
-- and alter tables). See docs/deployment/ORACLE_DEPLOYMENT.md §Database roles for the
-- optional split into a migration owner and a runtime role.

CREATE ROLE jsos_app WITH LOGIN NOSUPERUSER NOCREATEDB NOCREATEROLE NOREPLICATION NOBYPASSRLS
    PASSWORD :app_password;
ALTER ROLE jsos_app SET statement_timeout = '120s';
ALTER ROLE jsos_app SET idle_in_transaction_session_timeout = '60s';

CREATE DATABASE job_search_os OWNER jsos_app ENCODING 'UTF8' TEMPLATE template0;

-- Nobody else may connect.
REVOKE ALL ON DATABASE job_search_os FROM PUBLIC;
GRANT CONNECT, TEMPORARY ON DATABASE job_search_os TO jsos_app;

\connect job_search_os
-- PostgreSQL 15+ already restricts CREATE on public; state it for older ones.
REVOKE CREATE ON SCHEMA public FROM PUBLIC;
ALTER SCHEMA public OWNER TO jsos_app;
