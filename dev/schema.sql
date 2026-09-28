-- subset of the immich schema used by imora, dumped from a gallery 5.7.0 database.
CREATE EXTENSION IF NOT EXISTS "uuid-ossp";

CREATE OR REPLACE FUNCTION public.immich_uuid_v7(p_timestamp timestamp with time zone DEFAULT clock_timestamp())
 RETURNS uuid
 LANGUAGE sql
AS $function$
    select encode(
      set_bit(
        set_bit(
          overlay(uuid_send(gen_random_uuid())
                  placing substring(int8send(floor(extract(epoch from p_timestamp) * 1000)::bigint) from 3)
                  from 1 for 6
          ),
          52, 1
        ),
        53, 1
      ),
      'hex')::uuid;
  $function$
;
CREATE OR REPLACE FUNCTION public.updated_at()
 RETURNS trigger
 LANGUAGE plpgsql
AS $function$
    DECLARE
        clock_timestamp TIMESTAMP := clock_timestamp();
    BEGIN
        new."updatedAt" = clock_timestamp;
        new."updateId" = immich_uuid_v7(clock_timestamp);
        return new;
    END;
  $function$
;
CREATE OR REPLACE FUNCTION public.user_delete_audit()
 RETURNS trigger
 LANGUAGE plpgsql
AS $function$
    BEGIN
      INSERT INTO user_audit ("userId")
      SELECT "id"
      FROM OLD;
      RETURN NULL;
    END
  $function$
;
CREATE OR REPLACE FUNCTION public.user_metadata_audit()
 RETURNS trigger
 LANGUAGE plpgsql
AS $function$
    BEGIN
      INSERT INTO user_metadata_audit ("userId", "key")
      SELECT "userId", "key"
      FROM OLD;
      RETURN NULL;
    END
  $function$
;
--
-- PostgreSQL database dump
--

\restrict 6MUR5a6cCVra41otmn2D7LLlTUC1RuTFO27apFCDbo0D3d5qB3AX0fothpPSFgV

-- Dumped from database version 16.15 (Debian 16.15-1.pgdg13+2)
-- Dumped by pg_dump version 16.15 (Debian 16.15-1.pgdg13+2)




--
-- Name: api_key; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.api_key (
    name character varying NOT NULL,
    key bytea NOT NULL,
    "userId" uuid NOT NULL,
    "createdAt" timestamp with time zone DEFAULT now() NOT NULL,
    "updatedAt" timestamp with time zone DEFAULT now() NOT NULL,
    id uuid DEFAULT public.uuid_generate_v4() NOT NULL,
    permissions character varying[] NOT NULL,
    "updateId" uuid DEFAULT public.immich_uuid_v7() NOT NULL
);


--
-- Name: cluster_group; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.cluster_group (
    id uuid DEFAULT public.uuid_generate_v4() NOT NULL,
    name character varying,
    "createdAt" timestamp with time zone DEFAULT now() NOT NULL,
    "updatedAt" timestamp with time zone DEFAULT now() NOT NULL,
    "updateId" uuid DEFAULT public.immich_uuid_v7() NOT NULL
);


--
-- Name: session; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.session (
    id uuid DEFAULT public.uuid_generate_v4() NOT NULL,
    token bytea NOT NULL,
    "createdAt" timestamp with time zone DEFAULT now() NOT NULL,
    "updatedAt" timestamp with time zone DEFAULT now() NOT NULL,
    "userId" uuid NOT NULL,
    "deviceType" character varying DEFAULT ''::character varying NOT NULL,
    "deviceOS" character varying DEFAULT ''::character varying NOT NULL,
    "updateId" uuid DEFAULT public.immich_uuid_v7() NOT NULL,
    "pinExpiresAt" timestamp with time zone,
    "expiresAt" timestamp with time zone,
    "parentId" uuid,
    "isPendingSyncReset" boolean DEFAULT false NOT NULL,
    "appVersion" character varying,
    "oauthSid" character varying,
    "oauthBearerToken" character varying
);


--
-- Name: session_sync_checkpoint; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.session_sync_checkpoint (
    "sessionId" uuid NOT NULL,
    type character varying NOT NULL,
    "createdAt" timestamp with time zone DEFAULT now() NOT NULL,
    "updatedAt" timestamp with time zone DEFAULT now() NOT NULL,
    ack character varying NOT NULL,
    "updateId" uuid DEFAULT public.immich_uuid_v7() NOT NULL
);


--
-- Name: system_metadata; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.system_metadata (
    key character varying NOT NULL,
    value jsonb NOT NULL
);


--
-- Name: user; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public."user" (
    id uuid DEFAULT public.uuid_generate_v4() NOT NULL,
    email character varying NOT NULL,
    password character varying,
    "createdAt" timestamp with time zone DEFAULT now() NOT NULL,
    "profileImagePath" character varying DEFAULT ''::character varying NOT NULL,
    "isAdmin" boolean DEFAULT false NOT NULL,
    "shouldChangePassword" boolean DEFAULT true NOT NULL,
    "deletedAt" timestamp with time zone,
    "oauthId" character varying DEFAULT ''::character varying NOT NULL,
    "updatedAt" timestamp with time zone DEFAULT now() NOT NULL,
    "storageLabel" character varying,
    name character varying DEFAULT ''::character varying NOT NULL,
    "quotaSizeInBytes" bigint,
    "quotaUsageInBytes" bigint DEFAULT 0 NOT NULL,
    status character varying DEFAULT 'active'::character varying NOT NULL,
    "profileChangedAt" timestamp with time zone DEFAULT now() NOT NULL,
    "updateId" uuid DEFAULT public.immich_uuid_v7() NOT NULL,
    "avatarColor" character varying,
    "pinCode" character varying,
    "clusterGroupId" uuid NOT NULL
);


--
-- Name: user_audit; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.user_audit (
    "userId" uuid NOT NULL,
    "deletedAt" timestamp with time zone DEFAULT clock_timestamp() NOT NULL,
    id uuid DEFAULT public.immich_uuid_v7() NOT NULL
);


--
-- Name: user_metadata; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.user_metadata (
    "userId" uuid NOT NULL,
    key character varying NOT NULL,
    value jsonb NOT NULL,
    "updateId" uuid DEFAULT public.immich_uuid_v7() NOT NULL,
    "updatedAt" timestamp with time zone DEFAULT now() NOT NULL
);


--
-- Name: user_metadata_audit; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.user_metadata_audit (
    id uuid DEFAULT public.immich_uuid_v7() NOT NULL,
    "userId" uuid NOT NULL,
    key character varying NOT NULL,
    "deletedAt" timestamp with time zone DEFAULT clock_timestamp() NOT NULL
);


--
-- Name: api_key api_key_pkey; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.api_key
    ADD CONSTRAINT api_key_pkey PRIMARY KEY (id);


--
-- Name: cluster_group cluster_group_pkey; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.cluster_group
    ADD CONSTRAINT cluster_group_pkey PRIMARY KEY (id);


--
-- Name: session session_pkey; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.session
    ADD CONSTRAINT session_pkey PRIMARY KEY (id);


--
-- Name: session_sync_checkpoint session_sync_checkpoint_pkey; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.session_sync_checkpoint
    ADD CONSTRAINT session_sync_checkpoint_pkey PRIMARY KEY ("sessionId", type);


--
-- Name: system_metadata system_metadata_pkey; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.system_metadata
    ADD CONSTRAINT system_metadata_pkey PRIMARY KEY (key);


--
-- Name: user_audit user_audit_pkey; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.user_audit
    ADD CONSTRAINT user_audit_pkey PRIMARY KEY (id);


--
-- Name: user user_email_uq; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public."user"
    ADD CONSTRAINT user_email_uq UNIQUE (email);


--
-- Name: user_metadata_audit user_metadata_audit_pkey; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.user_metadata_audit
    ADD CONSTRAINT user_metadata_audit_pkey PRIMARY KEY (id);


--
-- Name: user_metadata user_metadata_pkey; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.user_metadata
    ADD CONSTRAINT user_metadata_pkey PRIMARY KEY ("userId", key);


--
-- Name: user user_pkey; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public."user"
    ADD CONSTRAINT user_pkey PRIMARY KEY (id);


--
-- Name: user user_storageLabel_uq; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public."user"
    ADD CONSTRAINT "user_storageLabel_uq" UNIQUE ("storageLabel");


--
-- Name: IDX_user_metadata_audit_deleted_at; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX "IDX_user_metadata_audit_deleted_at" ON public.user_metadata_audit USING btree ("deletedAt");


--
-- Name: IDX_user_metadata_audit_key; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX "IDX_user_metadata_audit_key" ON public.user_metadata_audit USING btree (key);


--
-- Name: IDX_user_metadata_audit_user_id; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX "IDX_user_metadata_audit_user_id" ON public.user_metadata_audit USING btree ("userId");


--
-- Name: IDX_user_metadata_update_id; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX "IDX_user_metadata_update_id" ON public.user_metadata USING btree ("updateId");


--
-- Name: IDX_user_metadata_updated_at; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX "IDX_user_metadata_updated_at" ON public.user_metadata USING btree ("updatedAt");


--
-- Name: api_key_key_idx; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX api_key_key_idx ON public.api_key USING btree (key);


--
-- Name: api_key_updateId_idx; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX "api_key_updateId_idx" ON public.api_key USING btree ("updateId");


--
-- Name: api_key_userId_idx; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX "api_key_userId_idx" ON public.api_key USING btree ("userId");


--
-- Name: cluster_group_updateId_idx; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX "cluster_group_updateId_idx" ON public.cluster_group USING btree ("updateId");


--
-- Name: session_oauthSid_idx; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX "session_oauthSid_idx" ON public.session USING btree ("oauthSid");


--
-- Name: session_parentId_idx; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX "session_parentId_idx" ON public.session USING btree ("parentId");


--
-- Name: session_sync_checkpoint_sessionId_idx; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX "session_sync_checkpoint_sessionId_idx" ON public.session_sync_checkpoint USING btree ("sessionId");


--
-- Name: session_sync_checkpoint_updateId_idx; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX "session_sync_checkpoint_updateId_idx" ON public.session_sync_checkpoint USING btree ("updateId");


--
-- Name: session_token_idx; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX session_token_idx ON public.session USING btree (token);


--
-- Name: session_updateId_idx; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX "session_updateId_idx" ON public.session USING btree ("updateId");


--
-- Name: session_userId_idx; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX "session_userId_idx" ON public.session USING btree ("userId");


--
-- Name: user_audit_deletedAt_idx; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX "user_audit_deletedAt_idx" ON public.user_audit USING btree ("deletedAt");


--
-- Name: user_clusterGroupId_idx; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX "user_clusterGroupId_idx" ON public."user" USING btree ("clusterGroupId");


--
-- Name: user_updateId_idx; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX "user_updateId_idx" ON public."user" USING btree ("updateId");


--
-- Name: user_updatedAt_id_idx; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX "user_updatedAt_id_idx" ON public."user" USING btree ("updatedAt", id);


--
-- Name: api_key api_key_updatedAt; Type: TRIGGER; Schema: public; Owner: -
--

CREATE TRIGGER "api_key_updatedAt" BEFORE UPDATE ON public.api_key FOR EACH ROW EXECUTE FUNCTION public.updated_at();


--
-- Name: cluster_group cluster_group_updatedAt; Type: TRIGGER; Schema: public; Owner: -
--

CREATE TRIGGER "cluster_group_updatedAt" BEFORE UPDATE ON public.cluster_group FOR EACH ROW EXECUTE FUNCTION public.updated_at();


--
-- Name: session_sync_checkpoint session_sync_checkpoint_updatedAt; Type: TRIGGER; Schema: public; Owner: -
--

CREATE TRIGGER "session_sync_checkpoint_updatedAt" BEFORE UPDATE ON public.session_sync_checkpoint FOR EACH ROW EXECUTE FUNCTION public.updated_at();


--
-- Name: session session_updatedAt; Type: TRIGGER; Schema: public; Owner: -
--

CREATE TRIGGER "session_updatedAt" BEFORE UPDATE ON public.session FOR EACH ROW EXECUTE FUNCTION public.updated_at();


--
-- Name: user user_delete_audit; Type: TRIGGER; Schema: public; Owner: -
--

CREATE TRIGGER user_delete_audit AFTER DELETE ON public."user" REFERENCING OLD TABLE AS old FOR EACH STATEMENT WHEN ((pg_trigger_depth() = 0)) EXECUTE FUNCTION public.user_delete_audit();


--
-- Name: user_metadata user_metadata_audit; Type: TRIGGER; Schema: public; Owner: -
--

CREATE TRIGGER user_metadata_audit AFTER DELETE ON public.user_metadata REFERENCING OLD TABLE AS old FOR EACH STATEMENT WHEN ((pg_trigger_depth() = 0)) EXECUTE FUNCTION public.user_metadata_audit();


--
-- Name: user_metadata user_metadata_updated_at; Type: TRIGGER; Schema: public; Owner: -
--

CREATE TRIGGER user_metadata_updated_at BEFORE UPDATE ON public.user_metadata FOR EACH ROW EXECUTE FUNCTION public.updated_at();


--
-- Name: user user_updatedAt; Type: TRIGGER; Schema: public; Owner: -
--

CREATE TRIGGER "user_updatedAt" BEFORE UPDATE ON public."user" FOR EACH ROW EXECUTE FUNCTION public.updated_at();


--
-- Name: api_key api_key_userId_fkey; Type: FK CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.api_key
    ADD CONSTRAINT "api_key_userId_fkey" FOREIGN KEY ("userId") REFERENCES public."user"(id) ON UPDATE CASCADE ON DELETE CASCADE;


--
-- Name: session session_parentId_fkey; Type: FK CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.session
    ADD CONSTRAINT "session_parentId_fkey" FOREIGN KEY ("parentId") REFERENCES public.session(id) ON UPDATE CASCADE ON DELETE CASCADE;


--
-- Name: session_sync_checkpoint session_sync_checkpoint_sessionId_fkey; Type: FK CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.session_sync_checkpoint
    ADD CONSTRAINT "session_sync_checkpoint_sessionId_fkey" FOREIGN KEY ("sessionId") REFERENCES public.session(id) ON UPDATE CASCADE ON DELETE CASCADE;


--
-- Name: session session_userId_fkey; Type: FK CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.session
    ADD CONSTRAINT "session_userId_fkey" FOREIGN KEY ("userId") REFERENCES public."user"(id) ON UPDATE CASCADE ON DELETE CASCADE;


--
-- Name: user user_clusterGroupId_fkey; Type: FK CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public."user"
    ADD CONSTRAINT "user_clusterGroupId_fkey" FOREIGN KEY ("clusterGroupId") REFERENCES public.cluster_group(id) ON UPDATE CASCADE;


--
-- Name: user_metadata user_metadata_userId_fkey; Type: FK CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.user_metadata
    ADD CONSTRAINT "user_metadata_userId_fkey" FOREIGN KEY ("userId") REFERENCES public."user"(id) ON UPDATE CASCADE ON DELETE CASCADE;


--
-- PostgreSQL database dump complete
--

\unrestrict 6MUR5a6cCVra41otmn2D7LLlTUC1RuTFO27apFCDbo0D3d5qB3AX0fothpPSFgV


-- album and shared_link, without foreign keys to tables imora does not mirror.
--
-- PostgreSQL database dump
--

\restrict Ncgs2cxrk1FP9hXGEZfU9Tr44zSd7ZOFYVDIEQq0pbZ2rl1imUy1XOa9VhTESrj

-- Dumped from database version 16.15 (Debian 16.15-1.pgdg13+2)
-- Dumped by pg_dump version 16.15 (Debian 16.15-1.pgdg13+2)




--
-- Name: album; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.album (
    id uuid DEFAULT public.uuid_generate_v4() NOT NULL,
    "albumName" character varying DEFAULT 'Untitled Album'::character varying NOT NULL,
    "createdAt" timestamp with time zone DEFAULT now() NOT NULL,
    "albumThumbnailAssetId" uuid,
    "updatedAt" timestamp with time zone DEFAULT now() NOT NULL,
    description text,
    "deletedAt" timestamp with time zone,
    "isActivityEnabled" boolean DEFAULT true NOT NULL,
    "order" character varying DEFAULT 'desc'::character varying NOT NULL,
    "updateId" uuid DEFAULT public.immich_uuid_v7() NOT NULL
);


--
-- Name: COLUMN album."albumThumbnailAssetId"; Type: COMMENT; Schema: public; Owner: -
--

COMMENT ON COLUMN public.album."albumThumbnailAssetId" IS 'Asset ID to be used as thumbnail';


--
-- Name: shared_link; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.shared_link (
    id uuid DEFAULT public.uuid_generate_v4() NOT NULL,
    description character varying,
    "userId" uuid NOT NULL,
    key bytea NOT NULL,
    type character varying NOT NULL,
    "createdAt" timestamp with time zone DEFAULT now() NOT NULL,
    "expiresAt" timestamp with time zone,
    "allowUpload" boolean DEFAULT false NOT NULL,
    "albumId" uuid,
    "allowDownload" boolean DEFAULT true NOT NULL,
    "showExif" boolean DEFAULT true NOT NULL,
    password character varying,
    slug character varying,
    "spaceId" uuid
);


--
-- Name: album album_pkey; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.album
    ADD CONSTRAINT album_pkey PRIMARY KEY (id);


--
-- Name: shared_link shared_link_key_uq; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.shared_link
    ADD CONSTRAINT shared_link_key_uq UNIQUE (key);


--
-- Name: shared_link shared_link_pkey; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.shared_link
    ADD CONSTRAINT shared_link_pkey PRIMARY KEY (id);


--
-- Name: shared_link shared_link_slug_uq; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.shared_link
    ADD CONSTRAINT shared_link_slug_uq UNIQUE (slug);


--
-- Name: album_albumThumbnailAssetId_idx; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX "album_albumThumbnailAssetId_idx" ON public.album USING btree ("albumThumbnailAssetId");


--
-- Name: album_updateId_idx; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX "album_updateId_idx" ON public.album USING btree ("updateId");


--
-- Name: shared_link_albumId_idx; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX "shared_link_albumId_idx" ON public.shared_link USING btree ("albumId");


--
-- Name: shared_link_key_idx; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX shared_link_key_idx ON public.shared_link USING btree (key);


--
-- Name: shared_link_spaceId_idx; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX "shared_link_spaceId_idx" ON public.shared_link USING btree ("spaceId");


--
-- Name: shared_link_userId_idx; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX "shared_link_userId_idx" ON public.shared_link USING btree ("userId");


--
-- Name: album album_soft_delete_shared_space_album; Type: TRIGGER; Schema: public; Owner: -
--




--
-- Name: album album_updatedAt; Type: TRIGGER; Schema: public; Owner: -
--

CREATE TRIGGER "album_updatedAt" BEFORE UPDATE ON public.album FOR EACH ROW EXECUTE FUNCTION public.updated_at();


--
-- Name: album album_albumThumbnailAssetId_fkey; Type: FK CONSTRAINT; Schema: public; Owner: -
--




--
-- Name: shared_link shared_link_albumId_fkey; Type: FK CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.shared_link
    ADD CONSTRAINT "shared_link_albumId_fkey" FOREIGN KEY ("albumId") REFERENCES public.album(id) ON UPDATE CASCADE ON DELETE CASCADE;


--
-- Name: shared_link shared_link_spaceId_fkey; Type: FK CONSTRAINT; Schema: public; Owner: -
--




--
-- Name: shared_link shared_link_userId_fkey; Type: FK CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.shared_link
    ADD CONSTRAINT "shared_link_userId_fkey" FOREIGN KEY ("userId") REFERENCES public."user"(id) ON UPDATE CASCADE ON DELETE CASCADE;


--
-- PostgreSQL database dump complete
--

\unrestrict Ncgs2cxrk1FP9hXGEZfU9Tr44zSd7ZOFYVDIEQq0pbZ2rl1imUy1XOa9VhTESrj


-- asset tables used by the timeline, dumped from the same database.
CREATE EXTENSION IF NOT EXISTS unaccent;
CREATE EXTENSION IF NOT EXISTS pg_trgm;
CREATE EXTENSION IF NOT EXISTS cube;
CREATE EXTENSION IF NOT EXISTS earthdistance;
CREATE EXTENSION IF NOT EXISTS vector;
CREATE TYPE public.album_user_role_enum AS ENUM (
    'owner',
    'editor',
    'viewer'
);

CREATE TYPE public.asset_checksum_algorithm_enum AS ENUM (
    'sha1',
    'sha1-path'
);

CREATE TYPE public.asset_visibility_enum AS ENUM (
    'archive',
    'timeline',
    'hidden',
    'locked'
);

CREATE TYPE public.assets_status_enum AS ENUM (
    'active',
    'trashed',
    'deleted'
);

CREATE TYPE public.sourcetype AS ENUM (
    'machine-learning',
    'exif',
    'manual'
);

CREATE FUNCTION public.f_unaccent(text) RETURNS text
    LANGUAGE sql IMMUTABLE STRICT PARALLEL SAFE
    RETURN public.unaccent('public.unaccent'::regdictionary, $1);

CREATE FUNCTION public.ll_to_earth_public(latitude double precision, longitude double precision) RETURNS public.earth
    LANGUAGE sql IMMUTABLE STRICT PARALLEL SAFE
    AS $$
    SELECT public.cube(public.cube(public.cube(public.earth()*cos(radians(latitude))*cos(radians(longitude))),public.earth()*cos(radians(latitude))*sin(radians(longitude))),public.earth()*sin(radians(latitude)))::public.earth
  $$;

CREATE TABLE public.album_asset (
    "albumId" uuid NOT NULL,
    "assetId" uuid NOT NULL,
    "createdAt" timestamp with time zone DEFAULT now() NOT NULL,
    "updatedAt" timestamp with time zone DEFAULT now() NOT NULL,
    "updateId" uuid DEFAULT public.immich_uuid_v7() NOT NULL
);

CREATE TABLE public.album_space_asset (
    "albumId" uuid NOT NULL,
    "assetId" uuid NOT NULL,
    "spaceId" uuid NOT NULL,
    "addedById" uuid,
    "addedAt" timestamp with time zone DEFAULT now() NOT NULL,
    "createId" uuid DEFAULT public.immich_uuid_v7() NOT NULL,
    "createdAt" timestamp with time zone DEFAULT now() NOT NULL,
    "updateId" uuid DEFAULT public.immich_uuid_v7() NOT NULL,
    "updatedAt" timestamp with time zone DEFAULT now() NOT NULL
);

CREATE TABLE public.album_user (
    "albumId" uuid NOT NULL,
    "userId" uuid NOT NULL,
    role public.album_user_role_enum DEFAULT 'editor'::public.album_user_role_enum NOT NULL,
    "updateId" uuid DEFAULT public.immich_uuid_v7() NOT NULL,
    "updatedAt" timestamp with time zone DEFAULT now() NOT NULL,
    "createId" uuid DEFAULT public.immich_uuid_v7() NOT NULL,
    "createdAt" timestamp with time zone DEFAULT now() NOT NULL
);

CREATE TABLE public.asset (
    id uuid DEFAULT public.uuid_generate_v4() NOT NULL,
    "ownerId" uuid NOT NULL,
    type character varying NOT NULL,
    "originalPath" character varying NOT NULL,
    "fileCreatedAt" timestamp with time zone NOT NULL,
    "fileModifiedAt" timestamp with time zone NOT NULL,
    "isFavorite" boolean DEFAULT false NOT NULL,
    duration integer,
    checksum bytea NOT NULL,
    "livePhotoVideoId" uuid,
    "updatedAt" timestamp with time zone DEFAULT now() NOT NULL,
    "createdAt" timestamp with time zone DEFAULT now() NOT NULL,
    "originalFileName" character varying NOT NULL,
    thumbhash bytea,
    "isOffline" boolean DEFAULT false NOT NULL,
    "libraryId" uuid,
    "isExternal" boolean DEFAULT false NOT NULL,
    "deletedAt" timestamp with time zone,
    "localDateTime" timestamp with time zone NOT NULL,
    "stackId" uuid,
    "duplicateId" uuid,
    status public.assets_status_enum DEFAULT 'active'::public.assets_status_enum NOT NULL,
    "updateId" uuid DEFAULT public.immich_uuid_v7() NOT NULL,
    visibility public.asset_visibility_enum DEFAULT 'timeline'::public.asset_visibility_enum NOT NULL,
    width integer,
    height integer,
    "isEdited" boolean DEFAULT false NOT NULL,
    "checksumAlgorithm" public.asset_checksum_algorithm_enum NOT NULL
);

CREATE TABLE public.asset_exif (
    "assetId" uuid NOT NULL,
    make character varying,
    model character varying,
    "exifImageWidth" integer,
    "exifImageHeight" integer,
    "fileSizeInByte" bigint,
    orientation character varying,
    "dateTimeOriginal" timestamp with time zone,
    "modifyDate" timestamp with time zone,
    "lensModel" character varying,
    "fNumber" double precision,
    "focalLength" double precision,
    iso integer,
    latitude double precision,
    longitude double precision,
    city character varying,
    state character varying,
    country character varying,
    description text DEFAULT ''::text NOT NULL,
    fps double precision,
    "exposureTime" character varying,
    "livePhotoCID" character varying,
    "timeZone" character varying,
    "projectionType" character varying,
    "profileDescription" character varying,
    colorspace character varying,
    "bitsPerSample" integer,
    "autoStackId" character varying,
    rating integer,
    "updatedAt" timestamp with time zone DEFAULT clock_timestamp() NOT NULL,
    "updateId" uuid DEFAULT public.immich_uuid_v7() NOT NULL,
    "lockedProperties" character varying[],
    tags character varying[]
);

CREATE TABLE public.asset_face (
    "assetId" uuid NOT NULL,
    "personGroupId" uuid,
    "imageWidth" integer DEFAULT 0 NOT NULL,
    "imageHeight" integer DEFAULT 0 NOT NULL,
    "boundingBoxX1" integer DEFAULT 0 NOT NULL,
    "boundingBoxY1" integer DEFAULT 0 NOT NULL,
    "boundingBoxX2" integer DEFAULT 0 NOT NULL,
    "boundingBoxY2" integer DEFAULT 0 NOT NULL,
    id uuid DEFAULT public.uuid_generate_v4() NOT NULL,
    "sourceType" public.sourcetype DEFAULT 'machine-learning'::public.sourcetype NOT NULL,
    "deletedAt" timestamp with time zone,
    "updatedAt" timestamp with time zone DEFAULT now() NOT NULL,
    "updateId" uuid DEFAULT public.immich_uuid_v7() NOT NULL,
    "isVisible" boolean DEFAULT true NOT NULL
);

CREATE TABLE public.asset_file (
    id uuid DEFAULT public.uuid_generate_v4() NOT NULL,
    "assetId" uuid NOT NULL,
    "createdAt" timestamp with time zone DEFAULT now() NOT NULL,
    "updatedAt" timestamp with time zone DEFAULT now() NOT NULL,
    type character varying NOT NULL,
    path character varying NOT NULL,
    "updateId" uuid DEFAULT public.immich_uuid_v7() NOT NULL,
    "isEdited" boolean DEFAULT false NOT NULL,
    "isProgressive" boolean DEFAULT false NOT NULL,
    "isTransparent" boolean DEFAULT false NOT NULL
);

CREATE TABLE public.library (
    id uuid DEFAULT public.uuid_generate_v4() NOT NULL,
    name character varying NOT NULL,
    "ownerId" uuid NOT NULL,
    "importPaths" text[] NOT NULL,
    "exclusionPatterns" text[] NOT NULL,
    "createdAt" timestamp with time zone DEFAULT now() NOT NULL,
    "updatedAt" timestamp with time zone DEFAULT now() NOT NULL,
    "deletedAt" timestamp with time zone,
    "refreshedAt" timestamp with time zone,
    "updateId" uuid DEFAULT public.immich_uuid_v7() NOT NULL,
    "createId" uuid DEFAULT public.immich_uuid_v7() NOT NULL
);

CREATE TABLE public.ocr_search (
    "assetId" uuid NOT NULL,
    text text NOT NULL
);

CREATE TABLE public.partner (
    "sharedById" uuid NOT NULL,
    "sharedWithId" uuid NOT NULL,
    "createdAt" timestamp with time zone DEFAULT now() NOT NULL,
    "updatedAt" timestamp with time zone DEFAULT now() NOT NULL,
    "inTimeline" boolean DEFAULT false NOT NULL,
    "updateId" uuid DEFAULT public.immich_uuid_v7() NOT NULL,
    "createId" uuid DEFAULT public.immich_uuid_v7() NOT NULL
);

CREATE TABLE public.shared_space (
    id uuid DEFAULT public.uuid_generate_v4() NOT NULL,
    name text NOT NULL,
    description text,
    "createdById" uuid NOT NULL,
    "createdAt" timestamp with time zone DEFAULT now() NOT NULL,
    "updatedAt" timestamp with time zone DEFAULT now() NOT NULL,
    "createId" uuid DEFAULT public.immich_uuid_v7() NOT NULL,
    "updateId" uuid DEFAULT public.immich_uuid_v7() NOT NULL,
    "thumbnailAssetId" uuid,
    color character varying(20),
    "lastActivityAt" timestamp with time zone,
    "thumbnailCropY" integer,
    "faceRecognitionEnabled" boolean DEFAULT true NOT NULL,
    "petsEnabled" boolean DEFAULT true NOT NULL
);

CREATE TABLE public.shared_space_album (
    "spaceId" uuid NOT NULL,
    "albumId" uuid NOT NULL,
    "addedById" uuid,
    "showInTimeline" boolean DEFAULT true NOT NULL,
    "createdAt" timestamp with time zone DEFAULT now() NOT NULL,
    "updatedAt" timestamp with time zone DEFAULT now() NOT NULL,
    "createId" uuid DEFAULT public.immich_uuid_v7() NOT NULL,
    "updateId" uuid DEFAULT public.immich_uuid_v7() NOT NULL,
    "folderId" uuid
);

CREATE TABLE public.shared_space_album_hidden (
    "spaceId" uuid NOT NULL,
    "albumId" uuid NOT NULL,
    "userId" uuid NOT NULL,
    "createdAt" timestamp with time zone DEFAULT now() NOT NULL,
    "updatedAt" timestamp with time zone DEFAULT now() NOT NULL,
    "createId" uuid DEFAULT public.immich_uuid_v7() NOT NULL,
    "updateId" uuid DEFAULT public.immich_uuid_v7() NOT NULL
);

CREATE TABLE public.shared_space_asset (
    "spaceId" uuid NOT NULL,
    "assetId" uuid NOT NULL,
    "addedById" uuid,
    "addedAt" timestamp with time zone DEFAULT now() NOT NULL,
    "createId" uuid DEFAULT public.immich_uuid_v7() NOT NULL,
    "createdAt" timestamp with time zone DEFAULT now() NOT NULL,
    "updateId" uuid DEFAULT public.immich_uuid_v7() NOT NULL,
    "updatedAt" timestamp with time zone DEFAULT now() NOT NULL
);

CREATE TABLE public.shared_space_library (
    "spaceId" uuid NOT NULL,
    "libraryId" uuid NOT NULL,
    "addedById" uuid,
    "createdAt" timestamp with time zone DEFAULT now() NOT NULL,
    "createId" uuid DEFAULT public.immich_uuid_v7() NOT NULL,
    "updateId" uuid DEFAULT public.immich_uuid_v7() NOT NULL,
    "updatedAt" timestamp with time zone DEFAULT now() NOT NULL
);

CREATE TABLE public.shared_space_member (
    "spaceId" uuid NOT NULL,
    "userId" uuid NOT NULL,
    role character varying DEFAULT 'viewer'::character varying NOT NULL,
    "joinedAt" timestamp with time zone DEFAULT now() NOT NULL,
    "showInTimeline" boolean DEFAULT true NOT NULL,
    "lastViewedAt" timestamp with time zone,
    "createId" uuid DEFAULT public.immich_uuid_v7() NOT NULL,
    "createdAt" timestamp with time zone DEFAULT now() NOT NULL,
    "updateId" uuid DEFAULT public.immich_uuid_v7() NOT NULL,
    "updatedAt" timestamp with time zone DEFAULT now() NOT NULL,
    "sharePersonMetadata" boolean DEFAULT true NOT NULL
);

CREATE TABLE public.stack (
    id uuid DEFAULT public.uuid_generate_v4() NOT NULL,
    "primaryAssetId" uuid NOT NULL,
    "ownerId" uuid NOT NULL,
    "createdAt" timestamp with time zone DEFAULT now() NOT NULL,
    "updatedAt" timestamp with time zone DEFAULT now() NOT NULL,
    "updateId" uuid DEFAULT public.immich_uuid_v7() NOT NULL
);

CREATE TABLE public.tag (
    id uuid DEFAULT public.uuid_generate_v4() NOT NULL,
    "userId" uuid NOT NULL,
    value character varying NOT NULL,
    "createdAt" timestamp with time zone DEFAULT now() NOT NULL,
    "updatedAt" timestamp with time zone DEFAULT now() NOT NULL,
    color character varying,
    "parentId" uuid,
    "updateId" uuid DEFAULT public.immich_uuid_v7() NOT NULL
);

CREATE TABLE public.tag_asset (
    "assetId" uuid NOT NULL,
    "tagId" uuid NOT NULL
);

CREATE TABLE public.tag_closure (
    id_ancestor uuid NOT NULL,
    id_descendant uuid NOT NULL
);

ALTER TABLE ONLY public.album_asset
    ADD CONSTRAINT album_asset_pkey PRIMARY KEY ("albumId", "assetId");

ALTER TABLE ONLY public.album_space_asset
    ADD CONSTRAINT album_space_asset_pkey PRIMARY KEY ("albumId", "assetId");

ALTER TABLE ONLY public.album_user
    ADD CONSTRAINT album_user_pkey PRIMARY KEY ("albumId", "userId");

ALTER TABLE ONLY public.asset_exif
    ADD CONSTRAINT asset_exif_pkey PRIMARY KEY ("assetId");

ALTER TABLE ONLY public.asset_face
    ADD CONSTRAINT asset_face_pkey PRIMARY KEY (id);

ALTER TABLE ONLY public.asset_file
    ADD CONSTRAINT "asset_file_assetId_type_isEdited_uq" UNIQUE ("assetId", type, "isEdited");

ALTER TABLE ONLY public.asset_file
    ADD CONSTRAINT asset_file_pkey PRIMARY KEY (id);

ALTER TABLE ONLY public.asset
    ADD CONSTRAINT asset_pkey PRIMARY KEY (id);

ALTER TABLE ONLY public.library
    ADD CONSTRAINT library_pkey PRIMARY KEY (id);

ALTER TABLE ONLY public.ocr_search
    ADD CONSTRAINT ocr_search_pkey PRIMARY KEY ("assetId");

ALTER TABLE ONLY public.partner
    ADD CONSTRAINT partner_pkey PRIMARY KEY ("sharedById", "sharedWithId");

ALTER TABLE ONLY public.shared_space_album_hidden
    ADD CONSTRAINT shared_space_album_hidden_pkey PRIMARY KEY ("spaceId", "albumId", "userId");

ALTER TABLE ONLY public.shared_space_album
    ADD CONSTRAINT shared_space_album_pkey PRIMARY KEY ("spaceId", "albumId");

ALTER TABLE ONLY public.shared_space_asset
    ADD CONSTRAINT shared_space_asset_pkey PRIMARY KEY ("spaceId", "assetId");

ALTER TABLE ONLY public.shared_space_library
    ADD CONSTRAINT shared_space_library_pkey PRIMARY KEY ("spaceId", "libraryId");

ALTER TABLE ONLY public.shared_space_member
    ADD CONSTRAINT shared_space_member_pkey PRIMARY KEY ("spaceId", "userId");

ALTER TABLE ONLY public.shared_space
    ADD CONSTRAINT shared_space_pkey PRIMARY KEY (id);

ALTER TABLE ONLY public.stack
    ADD CONSTRAINT stack_pkey PRIMARY KEY (id);

ALTER TABLE ONLY public.stack
    ADD CONSTRAINT "stack_primaryAssetId_uq" UNIQUE ("primaryAssetId");

ALTER TABLE ONLY public.tag_asset
    ADD CONSTRAINT tag_asset_pkey PRIMARY KEY ("assetId", "tagId");

ALTER TABLE ONLY public.tag_closure
    ADD CONSTRAINT tag_closure_pkey PRIMARY KEY (id_ancestor, id_descendant);

ALTER TABLE ONLY public.tag
    ADD CONSTRAINT tag_pkey PRIMARY KEY (id);

ALTER TABLE ONLY public.tag
    ADD CONSTRAINT "tag_userId_value_uq" UNIQUE ("userId", value);

CREATE INDEX "IDX_asset_exif_gist_earthcoord" ON public.asset_exif USING gist (public.ll_to_earth_public(latitude, longitude));

CREATE UNIQUE INDEX "UQ_assets_owner_checksum" ON public.asset USING btree ("ownerId", checksum) WHERE ("libraryId" IS NULL);

CREATE INDEX "album_asset_albumId_idx" ON public.album_asset USING btree ("albumId");

CREATE INDEX "album_asset_assetId_idx" ON public.album_asset USING btree ("assetId");

CREATE INDEX "album_asset_updateId_idx" ON public.album_asset USING btree ("updateId");

CREATE INDEX "album_space_asset_addedById_idx" ON public.album_space_asset USING btree ("addedById");

CREATE INDEX "album_space_asset_assetId_idx" ON public.album_space_asset USING btree ("assetId");

CREATE INDEX "album_space_asset_createId_idx" ON public.album_space_asset USING btree ("createId");

CREATE INDEX "album_space_asset_spaceId_idx" ON public.album_space_asset USING btree ("spaceId");

CREATE INDEX "album_space_asset_updateId_idx" ON public.album_space_asset USING btree ("updateId");

CREATE INDEX "album_user_albumId_idx" ON public.album_user USING btree ("albumId");

CREATE INDEX "album_user_createId_idx" ON public.album_user USING btree ("createId");

CREATE UNIQUE INDEX album_user_unique_owner ON public.album_user USING btree ("albumId") WHERE (role = 'owner'::public.album_user_role_enum);

CREATE INDEX "album_user_updateId_idx" ON public.album_user USING btree ("updateId");

CREATE INDEX "album_user_userId_idx" ON public.album_user USING btree ("userId");

CREATE INDEX asset_checksum_idx ON public.asset USING btree (checksum);

CREATE INDEX "asset_createdAt_idx" ON public.asset USING btree ("createdAt");

CREATE INDEX "asset_duplicateId_idx" ON public.asset USING btree ("duplicateId");

CREATE INDEX "asset_exif_autoStackId_idx" ON public.asset_exif USING btree ("autoStackId");

CREATE INDEX asset_exif_city_idx ON public.asset_exif USING btree (city);

CREATE INDEX "asset_exif_livePhotoCID_idx" ON public.asset_exif USING btree ("livePhotoCID");

CREATE INDEX "asset_exif_updateId_idx" ON public.asset_exif USING btree ("updateId");

CREATE INDEX "asset_face_assetId_personGroupId_idx" ON public.asset_face USING btree ("assetId", "personGroupId");

CREATE INDEX "asset_face_personGroupId_assetId_idx" ON public.asset_face USING btree ("personGroupId", "assetId");

CREATE INDEX "asset_face_personGroupId_assetId_notDeleted_isVisible_idx" ON public.asset_face USING btree ("personGroupId", "assetId") WHERE (("deletedAt" IS NULL) AND ("isVisible" IS TRUE));

CREATE INDEX "asset_fileCreatedAt_idx" ON public.asset USING btree ("fileCreatedAt");

CREATE INDEX "asset_file_assetId_idx" ON public.asset_file USING btree ("assetId");

CREATE INDEX "asset_file_updateId_idx" ON public.asset_file USING btree ("updateId");

CREATE INDEX "asset_id_stackId_idx" ON public.asset USING btree (id, "stackId");

CREATE INDEX "asset_id_timeline_notDeleted_idx" ON public.asset USING btree (id) WHERE ((visibility = 'timeline'::public.asset_visibility_enum) AND ("deletedAt" IS NULL));

CREATE INDEX "asset_libraryId_idx" ON public.asset USING btree ("libraryId");

CREATE INDEX "asset_livePhotoVideoId_idx" ON public.asset USING btree ("livePhotoVideoId");

CREATE INDEX "asset_localDateTime_idx" ON public.asset USING btree (((("localDateTime" AT TIME ZONE 'UTC'::text))::date));

CREATE INDEX "asset_localDateTime_month_idx" ON public.asset USING btree ((date_trunc('MONTH'::text, ("localDateTime" AT TIME ZONE 'UTC'::text)) AT TIME ZONE 'UTC'::text));

CREATE INDEX "asset_originalFileName_idx" ON public.asset USING btree ("originalFileName");

CREATE INDEX "asset_originalFilename_trigram_idx" ON public.asset USING gin (public.f_unaccent(("originalFileName")::text) public.gin_trgm_ops);

CREATE INDEX "asset_originalPath_libraryId_idx" ON public.asset USING btree ("originalPath", "libraryId");

CREATE INDEX "asset_ownerId_idx" ON public.asset USING btree ("ownerId");

CREATE UNIQUE INDEX "asset_ownerId_libraryId_checksum_idx" ON public.asset USING btree ("ownerId", "libraryId", checksum) WHERE ("libraryId" IS NOT NULL);

CREATE INDEX "asset_stackId_idx" ON public.asset USING btree ("stackId");

CREATE INDEX "asset_updateId_idx" ON public.asset USING btree ("updateId");

CREATE INDEX idx_asset_exif_description_trigram ON public.asset_exif USING gin (public.f_unaccent(description) public.gin_trgm_ops);

CREATE INDEX idx_ocr_search_text ON public.ocr_search USING gin (public.f_unaccent(text) public.gin_trgm_ops);

CREATE INDEX "library_createId_idx" ON public.library USING btree ("createId");

CREATE INDEX "library_ownerId_idx" ON public.library USING btree ("ownerId");

CREATE INDEX "library_updateId_idx" ON public.library USING btree ("updateId");

CREATE INDEX "partner_createId_idx" ON public.partner USING btree ("createId");

CREATE INDEX "partner_sharedWithId_idx" ON public.partner USING btree ("sharedWithId");

CREATE INDEX "partner_updateId_idx" ON public.partner USING btree ("updateId");

CREATE INDEX "shared_space_album_addedById_idx" ON public.shared_space_album USING btree ("addedById");

CREATE INDEX "shared_space_album_albumId_idx" ON public.shared_space_album USING btree ("albumId");

CREATE INDEX "shared_space_album_createId_idx" ON public.shared_space_album USING btree ("createId");

CREATE INDEX "shared_space_album_folderId_idx" ON public.shared_space_album USING btree ("folderId");

CREATE INDEX "shared_space_album_hidden_albumId_idx" ON public.shared_space_album_hidden USING btree ("albumId");

CREATE INDEX "shared_space_album_hidden_createId_idx" ON public.shared_space_album_hidden USING btree ("createId");

CREATE INDEX "shared_space_album_hidden_spaceId_albumId_idx" ON public.shared_space_album_hidden USING btree ("spaceId", "albumId");

CREATE INDEX "shared_space_album_hidden_updateId_idx" ON public.shared_space_album_hidden USING btree ("updateId");

CREATE INDEX "shared_space_album_hidden_userId_idx" ON public.shared_space_album_hidden USING btree ("userId");

CREATE INDEX "shared_space_album_updateId_idx" ON public.shared_space_album USING btree ("updateId");

CREATE INDEX "shared_space_asset_addedById_idx" ON public.shared_space_asset USING btree ("addedById");

CREATE INDEX "shared_space_asset_assetId_idx" ON public.shared_space_asset USING btree ("assetId");

CREATE INDEX "shared_space_asset_createId_idx" ON public.shared_space_asset USING btree ("createId");

CREATE INDEX "shared_space_asset_updateId_idx" ON public.shared_space_asset USING btree ("updateId");

CREATE INDEX "shared_space_createId_idx" ON public.shared_space USING btree ("createId");

CREATE INDEX "shared_space_createdById_idx" ON public.shared_space USING btree ("createdById");

CREATE INDEX "shared_space_library_addedById_idx" ON public.shared_space_library USING btree ("addedById");

CREATE INDEX "shared_space_library_createId_idx" ON public.shared_space_library USING btree ("createId");

CREATE INDEX "shared_space_library_libraryId_idx" ON public.shared_space_library USING btree ("libraryId");

CREATE INDEX "shared_space_library_updateId_idx" ON public.shared_space_library USING btree ("updateId");

CREATE INDEX "shared_space_member_createId_idx" ON public.shared_space_member USING btree ("createId");

CREATE INDEX "shared_space_member_updateId_idx" ON public.shared_space_member USING btree ("updateId");

CREATE INDEX "shared_space_member_userId_idx" ON public.shared_space_member USING btree ("userId");

CREATE INDEX "shared_space_thumbnailAssetId_idx" ON public.shared_space USING btree ("thumbnailAssetId");

CREATE INDEX "shared_space_updateId_idx" ON public.shared_space USING btree ("updateId");

CREATE INDEX "stack_ownerId_idx" ON public.stack USING btree ("ownerId");

CREATE INDEX "stack_primaryAssetId_idx" ON public.stack USING btree ("primaryAssetId");

CREATE INDEX "tag_asset_assetId_idx" ON public.tag_asset USING btree ("assetId");

CREATE INDEX "tag_asset_assetId_tagId_idx" ON public.tag_asset USING btree ("assetId", "tagId");

CREATE INDEX "tag_asset_tagId_idx" ON public.tag_asset USING btree ("tagId");

CREATE INDEX tag_closure_id_ancestor_idx ON public.tag_closure USING btree (id_ancestor);

CREATE INDEX tag_closure_id_descendant_idx ON public.tag_closure USING btree (id_descendant);

CREATE INDEX "tag_parentId_idx" ON public.tag USING btree ("parentId");

CREATE INDEX "tag_updateId_idx" ON public.tag USING btree ("updateId");

ALTER TABLE ONLY public.album_asset
    ADD CONSTRAINT "album_asset_albumId_fkey" FOREIGN KEY ("albumId") REFERENCES public.album(id) ON UPDATE CASCADE ON DELETE CASCADE;

ALTER TABLE ONLY public.album_asset
    ADD CONSTRAINT "album_asset_assetId_fkey" FOREIGN KEY ("assetId") REFERENCES public.asset(id) ON UPDATE CASCADE ON DELETE CASCADE;

ALTER TABLE ONLY public.album_space_asset
    ADD CONSTRAINT "album_space_asset_addedById_fkey" FOREIGN KEY ("addedById") REFERENCES public."user"(id) ON UPDATE CASCADE ON DELETE SET NULL;

ALTER TABLE ONLY public.album_space_asset
    ADD CONSTRAINT "album_space_asset_albumId_fkey" FOREIGN KEY ("albumId") REFERENCES public.album(id) ON UPDATE CASCADE ON DELETE CASCADE;

ALTER TABLE ONLY public.album_space_asset
    ADD CONSTRAINT "album_space_asset_assetId_fkey" FOREIGN KEY ("assetId") REFERENCES public.asset(id) ON UPDATE CASCADE ON DELETE CASCADE;

ALTER TABLE ONLY public.album_space_asset
    ADD CONSTRAINT "album_space_asset_spaceId_fkey" FOREIGN KEY ("spaceId") REFERENCES public.shared_space(id) ON DELETE CASCADE;

ALTER TABLE ONLY public.album_user
    ADD CONSTRAINT "album_user_albumId_fkey" FOREIGN KEY ("albumId") REFERENCES public.album(id) ON UPDATE CASCADE ON DELETE CASCADE;

ALTER TABLE ONLY public.album_user
    ADD CONSTRAINT "album_user_userId_fkey" FOREIGN KEY ("userId") REFERENCES public."user"(id) ON UPDATE CASCADE ON DELETE CASCADE;

ALTER TABLE ONLY public.asset_exif
    ADD CONSTRAINT "asset_exif_assetId_fkey" FOREIGN KEY ("assetId") REFERENCES public.asset(id) ON DELETE CASCADE;

ALTER TABLE ONLY public.asset_face
    ADD CONSTRAINT "asset_face_assetId_fkey" FOREIGN KEY ("assetId") REFERENCES public.asset(id) ON UPDATE CASCADE ON DELETE CASCADE;

ALTER TABLE ONLY public.asset_file
    ADD CONSTRAINT "asset_file_assetId_fkey" FOREIGN KEY ("assetId") REFERENCES public.asset(id) ON UPDATE CASCADE ON DELETE CASCADE;

ALTER TABLE ONLY public.asset
    ADD CONSTRAINT "asset_libraryId_fkey" FOREIGN KEY ("libraryId") REFERENCES public.library(id) ON UPDATE CASCADE ON DELETE CASCADE;

ALTER TABLE ONLY public.asset
    ADD CONSTRAINT "asset_livePhotoVideoId_fkey" FOREIGN KEY ("livePhotoVideoId") REFERENCES public.asset(id) ON UPDATE CASCADE ON DELETE SET NULL;

ALTER TABLE ONLY public.asset
    ADD CONSTRAINT "asset_ownerId_fkey" FOREIGN KEY ("ownerId") REFERENCES public."user"(id) ON UPDATE CASCADE ON DELETE CASCADE;

ALTER TABLE ONLY public.asset
    ADD CONSTRAINT "asset_stackId_fkey" FOREIGN KEY ("stackId") REFERENCES public.stack(id) ON UPDATE CASCADE ON DELETE SET NULL;

ALTER TABLE ONLY public.library
    ADD CONSTRAINT "library_ownerId_fkey" FOREIGN KEY ("ownerId") REFERENCES public."user"(id) ON UPDATE CASCADE ON DELETE CASCADE;

ALTER TABLE ONLY public.ocr_search
    ADD CONSTRAINT "ocr_search_assetId_fkey" FOREIGN KEY ("assetId") REFERENCES public.asset(id) ON UPDATE CASCADE ON DELETE CASCADE;

ALTER TABLE ONLY public.partner
    ADD CONSTRAINT "partner_sharedById_fkey" FOREIGN KEY ("sharedById") REFERENCES public."user"(id) ON DELETE CASCADE;

ALTER TABLE ONLY public.partner
    ADD CONSTRAINT "partner_sharedWithId_fkey" FOREIGN KEY ("sharedWithId") REFERENCES public."user"(id) ON DELETE CASCADE;

ALTER TABLE ONLY public.shared_space_album
    ADD CONSTRAINT "shared_space_album_addedById_fkey" FOREIGN KEY ("addedById") REFERENCES public."user"(id) ON DELETE SET NULL;

ALTER TABLE ONLY public.shared_space_album
    ADD CONSTRAINT "shared_space_album_albumId_fkey" FOREIGN KEY ("albumId") REFERENCES public.album(id) ON DELETE CASCADE;

ALTER TABLE ONLY public.shared_space_album_hidden
    ADD CONSTRAINT "shared_space_album_hidden_spaceId_albumId_fkey" FOREIGN KEY ("spaceId", "albumId") REFERENCES public.shared_space_album("spaceId", "albumId") ON DELETE CASCADE;

ALTER TABLE ONLY public.shared_space_album_hidden
    ADD CONSTRAINT "shared_space_album_hidden_userId_fkey" FOREIGN KEY ("userId") REFERENCES public."user"(id) ON UPDATE CASCADE ON DELETE CASCADE;

ALTER TABLE ONLY public.shared_space_album
    ADD CONSTRAINT "shared_space_album_spaceId_fkey" FOREIGN KEY ("spaceId") REFERENCES public.shared_space(id) ON DELETE CASCADE;

ALTER TABLE ONLY public.shared_space_asset
    ADD CONSTRAINT "shared_space_asset_addedById_fkey" FOREIGN KEY ("addedById") REFERENCES public."user"(id) ON DELETE SET NULL;

ALTER TABLE ONLY public.shared_space_asset
    ADD CONSTRAINT "shared_space_asset_assetId_fkey" FOREIGN KEY ("assetId") REFERENCES public.asset(id) ON DELETE CASCADE;

ALTER TABLE ONLY public.shared_space_asset
    ADD CONSTRAINT "shared_space_asset_spaceId_fkey" FOREIGN KEY ("spaceId") REFERENCES public.shared_space(id) ON DELETE CASCADE;

ALTER TABLE ONLY public.shared_space
    ADD CONSTRAINT "shared_space_createdById_fkey" FOREIGN KEY ("createdById") REFERENCES public."user"(id) ON DELETE CASCADE;

ALTER TABLE ONLY public.shared_space_library
    ADD CONSTRAINT "shared_space_library_addedById_fkey" FOREIGN KEY ("addedById") REFERENCES public."user"(id) ON DELETE SET NULL;

ALTER TABLE ONLY public.shared_space_library
    ADD CONSTRAINT "shared_space_library_libraryId_fkey" FOREIGN KEY ("libraryId") REFERENCES public.library(id) ON DELETE CASCADE;

ALTER TABLE ONLY public.shared_space_library
    ADD CONSTRAINT "shared_space_library_spaceId_fkey" FOREIGN KEY ("spaceId") REFERENCES public.shared_space(id) ON DELETE CASCADE;

ALTER TABLE ONLY public.shared_space_member
    ADD CONSTRAINT "shared_space_member_spaceId_fkey" FOREIGN KEY ("spaceId") REFERENCES public.shared_space(id) ON DELETE CASCADE;

ALTER TABLE ONLY public.shared_space_member
    ADD CONSTRAINT "shared_space_member_userId_fkey" FOREIGN KEY ("userId") REFERENCES public."user"(id) ON DELETE CASCADE;

ALTER TABLE ONLY public.shared_space
    ADD CONSTRAINT "shared_space_thumbnailAssetId_fkey" FOREIGN KEY ("thumbnailAssetId") REFERENCES public.asset(id) ON DELETE SET NULL;

ALTER TABLE ONLY public.stack
    ADD CONSTRAINT "stack_ownerId_fkey" FOREIGN KEY ("ownerId") REFERENCES public."user"(id) ON UPDATE CASCADE ON DELETE CASCADE;

ALTER TABLE ONLY public.stack
    ADD CONSTRAINT "stack_primaryAssetId_fkey" FOREIGN KEY ("primaryAssetId") REFERENCES public.asset(id);

ALTER TABLE ONLY public.tag_asset
    ADD CONSTRAINT "tag_asset_assetId_fkey" FOREIGN KEY ("assetId") REFERENCES public.asset(id) ON UPDATE CASCADE ON DELETE CASCADE;

ALTER TABLE ONLY public.tag_asset
    ADD CONSTRAINT "tag_asset_tagId_fkey" FOREIGN KEY ("tagId") REFERENCES public.tag(id) ON UPDATE CASCADE ON DELETE CASCADE;

ALTER TABLE ONLY public.tag_closure
    ADD CONSTRAINT tag_closure_id_ancestor_fkey FOREIGN KEY (id_ancestor) REFERENCES public.tag(id) ON DELETE CASCADE;

ALTER TABLE ONLY public.tag_closure
    ADD CONSTRAINT tag_closure_id_descendant_fkey FOREIGN KEY (id_descendant) REFERENCES public.tag(id) ON DELETE CASCADE;

ALTER TABLE ONLY public.tag
    ADD CONSTRAINT "tag_parentId_fkey" FOREIGN KEY ("parentId") REFERENCES public.tag(id) ON DELETE CASCADE;

ALTER TABLE ONLY public.tag
    ADD CONSTRAINT "tag_userId_fkey" FOREIGN KEY ("userId") REFERENCES public."user"(id) ON UPDATE CASCADE ON DELETE CASCADE;

-- activity and notifications, used by albums.
CREATE TABLE public.activity (
    id uuid DEFAULT public.uuid_generate_v4() NOT NULL,
    "createdAt" timestamp with time zone DEFAULT now() NOT NULL,
    "updatedAt" timestamp with time zone DEFAULT now() NOT NULL,
    "albumId" uuid NOT NULL,
    "userId" uuid NOT NULL,
    "assetId" uuid,
    comment text,
    "isLiked" boolean DEFAULT false NOT NULL,
    "updateId" uuid DEFAULT public.immich_uuid_v7() NOT NULL,
    CONSTRAINT activity_like_check CHECK ((((comment IS NULL) AND ("isLiked" = true)) OR ((comment IS NOT NULL) AND ("isLiked" = false))))
);

CREATE TABLE public.notification (
    id uuid DEFAULT public.uuid_generate_v4() NOT NULL,
    "createdAt" timestamp with time zone DEFAULT now() NOT NULL,
    "updatedAt" timestamp with time zone DEFAULT now() NOT NULL,
    "deletedAt" timestamp with time zone,
    "updateId" uuid DEFAULT public.immich_uuid_v7() NOT NULL,
    "userId" uuid,
    level character varying DEFAULT 'info'::character varying NOT NULL,
    type character varying DEFAULT 'info'::character varying NOT NULL,
    data jsonb,
    title character varying NOT NULL,
    description text,
    "readAt" timestamp with time zone
);

ALTER TABLE ONLY public.activity
    ADD CONSTRAINT activity_pkey PRIMARY KEY (id);

ALTER TABLE ONLY public.notification
    ADD CONSTRAINT notification_pkey PRIMARY KEY (id);

CREATE INDEX "activity_albumId_assetId_idx" ON public.activity USING btree ("albumId", "assetId");

CREATE INDEX "activity_albumId_idx" ON public.activity USING btree ("albumId");

CREATE INDEX "activity_assetId_idx" ON public.activity USING btree ("assetId");

CREATE UNIQUE INDEX activity_like_idx ON public.activity USING btree ("assetId", "userId", "albumId") WHERE ("isLiked" = true);

CREATE INDEX "activity_updateId_idx" ON public.activity USING btree ("updateId");

CREATE INDEX "activity_userId_idx" ON public.activity USING btree ("userId");

CREATE INDEX "notification_updateId_idx" ON public.notification USING btree ("updateId");

CREATE INDEX "notification_userId_idx" ON public.notification USING btree ("userId");

ALTER TABLE ONLY public.activity
    ADD CONSTRAINT "activity_albumId_assetId_fkey" FOREIGN KEY ("albumId", "assetId") REFERENCES public.album_asset("albumId", "assetId") ON DELETE CASCADE;

ALTER TABLE ONLY public.activity
    ADD CONSTRAINT "activity_albumId_fkey" FOREIGN KEY ("albumId") REFERENCES public.album(id) ON UPDATE CASCADE ON DELETE CASCADE;

ALTER TABLE ONLY public.activity
    ADD CONSTRAINT "activity_assetId_fkey" FOREIGN KEY ("assetId") REFERENCES public.asset(id) ON UPDATE CASCADE ON DELETE CASCADE;

ALTER TABLE ONLY public.activity
    ADD CONSTRAINT "activity_userId_fkey" FOREIGN KEY ("userId") REFERENCES public."user"(id) ON UPDATE CASCADE ON DELETE CASCADE;

ALTER TABLE ONLY public.notification
    ADD CONSTRAINT "notification_userId_fkey" FOREIGN KEY ("userId") REFERENCES public."user"(id) ON UPDATE CASCADE ON DELETE CASCADE;

-- shared_link_asset, the assets of individual shared links.

CREATE TABLE public.shared_link_asset (
    "assetId" uuid NOT NULL,
    "sharedLinkId" uuid NOT NULL
);

ALTER TABLE ONLY public.shared_link_asset
    ADD CONSTRAINT shared_link_asset_pkey PRIMARY KEY ("assetId", "sharedLinkId");

CREATE INDEX "shared_link_asset_assetId_idx" ON public.shared_link_asset USING btree ("assetId");

CREATE INDEX "shared_link_asset_sharedLinkId_idx" ON public.shared_link_asset USING btree ("sharedLinkId");

ALTER TABLE ONLY public.shared_link_asset
    ADD CONSTRAINT "shared_link_asset_assetId_fkey" FOREIGN KEY ("assetId") REFERENCES public.asset(id) ON UPDATE CASCADE ON DELETE CASCADE;

ALTER TABLE ONLY public.shared_link_asset
    ADD CONSTRAINT "shared_link_asset_sharedLinkId_fkey" FOREIGN KEY ("sharedLinkId") REFERENCES public.shared_link(id) ON UPDATE CASCADE ON DELETE CASCADE;


-- viewer tables: people, face identities, ocr, edits and space audit tables, from production.

CREATE TABLE public.album_space_asset_audit (
    id uuid DEFAULT public.immich_uuid_v7() NOT NULL,
    "albumId" uuid NOT NULL,
    "assetId" uuid NOT NULL,
    "deletedAt" timestamp with time zone DEFAULT clock_timestamp() NOT NULL
);

CREATE TABLE public.asset_duplicate_checksum (
    "assetId" uuid NOT NULL,
    "ownerId" uuid NOT NULL,
    checksum bytea NOT NULL
);

CREATE TABLE public.asset_edit (
    id uuid DEFAULT public.uuid_generate_v4() NOT NULL,
    "assetId" uuid NOT NULL,
    action character varying NOT NULL,
    parameters jsonb NOT NULL,
    sequence integer NOT NULL,
    "updatedAt" timestamp with time zone DEFAULT now() NOT NULL,
    "updateId" uuid DEFAULT public.immich_uuid_v7() NOT NULL
);

CREATE TABLE public.asset_ocr (
    id uuid DEFAULT public.uuid_generate_v4() NOT NULL,
    "assetId" uuid NOT NULL,
    x1 real NOT NULL,
    y1 real NOT NULL,
    x2 real NOT NULL,
    y2 real NOT NULL,
    x3 real NOT NULL,
    y3 real NOT NULL,
    x4 real NOT NULL,
    y4 real NOT NULL,
    "boxScore" real NOT NULL,
    "textScore" real NOT NULL,
    text text NOT NULL,
    "isVisible" boolean DEFAULT true NOT NULL,
    "updateId" uuid DEFAULT public.immich_uuid_v7() NOT NULL,
    "updatedAt" timestamp with time zone DEFAULT now() NOT NULL
);

CREATE TABLE public.face_identity (
    id uuid DEFAULT public.immich_uuid_v7() NOT NULL,
    type character varying DEFAULT 'person'::character varying NOT NULL,
    "representativeFaceId" uuid,
    "createdAt" timestamp with time zone DEFAULT now() NOT NULL,
    "updatedAt" timestamp with time zone DEFAULT now() NOT NULL,
    "updateId" uuid DEFAULT public.immich_uuid_v7() NOT NULL,
    CONSTRAINT face_identity_type_chk CHECK (((type)::text = ANY ((ARRAY['person'::character varying, 'pet'::character varying])::text[])))
);

CREATE TABLE public.face_identity_face (
    "assetFaceId" uuid NOT NULL,
    "identityId" uuid NOT NULL,
    source character varying DEFAULT 'owner-person'::character varying NOT NULL,
    confidence double precision,
    "createdAt" timestamp with time zone DEFAULT now() NOT NULL,
    "updatedAt" timestamp with time zone DEFAULT now() NOT NULL,
    "updateId" uuid DEFAULT public.immich_uuid_v7() NOT NULL,
    CONSTRAINT face_identity_face_source_chk CHECK (((source)::text = ANY ((ARRAY['owner-person'::character varying, 'ml'::character varying, 'backfill'::character varying, 'shared-space-evidence'::character varying, 'manual'::character varying, 'import'::character varying])::text[])))
);

CREATE TABLE public.person (
    "createdAt" timestamp with time zone DEFAULT now() NOT NULL,
    "updatedAt" timestamp with time zone DEFAULT now() NOT NULL,
    "ownerId" uuid NOT NULL,
    name character varying DEFAULT ''::character varying NOT NULL,
    "thumbnailPath" character varying DEFAULT ''::character varying NOT NULL,
    "isHidden" boolean DEFAULT false NOT NULL,
    "birthDate" date,
    "faceAssetId" uuid,
    "isFavorite" boolean DEFAULT false NOT NULL,
    color character varying,
    "updateId" uuid DEFAULT public.immich_uuid_v7() NOT NULL,
    "personGroupId" uuid NOT NULL,
    type character varying DEFAULT 'person'::character varying NOT NULL,
    species character varying,
    "identityId" uuid,
    CONSTRAINT "person_birthDate_chk" CHECK (("birthDate" <= CURRENT_DATE))
);

CREATE TABLE public.person_group (
    id uuid DEFAULT public.uuid_generate_v4() NOT NULL,
    "clusterGroupId" uuid NOT NULL,
    "createdAt" timestamp with time zone DEFAULT now() NOT NULL,
    "createId" uuid DEFAULT public.immich_uuid_v7() NOT NULL,
    "updatedAt" timestamp with time zone DEFAULT now() NOT NULL,
    "updateId" uuid DEFAULT public.immich_uuid_v7() NOT NULL
);

CREATE TABLE public.shared_space_album_asset_audit (
    id uuid DEFAULT public.immich_uuid_v7() NOT NULL,
    "albumId" uuid NOT NULL,
    "assetId" uuid NOT NULL,
    "deletedAt" timestamp with time zone DEFAULT clock_timestamp() NOT NULL
);

CREATE TABLE public.shared_space_asset_audit (
    id uuid DEFAULT public.immich_uuid_v7() NOT NULL,
    "spaceId" uuid NOT NULL,
    "assetId" uuid NOT NULL,
    "deletedAt" timestamp with time zone DEFAULT clock_timestamp() NOT NULL
);

CREATE TABLE public.shared_space_library_asset_audit (
    id uuid DEFAULT public.immich_uuid_v7() NOT NULL,
    "libraryId" uuid NOT NULL,
    "assetId" uuid NOT NULL,
    "deletedAt" timestamp with time zone DEFAULT clock_timestamp() NOT NULL
);

CREATE TABLE public.shared_space_person (
    id uuid DEFAULT public.uuid_generate_v4() NOT NULL,
    "spaceId" uuid NOT NULL,
    name character varying DEFAULT ''::character varying NOT NULL,
    "representativeFaceId" uuid,
    "isHidden" boolean DEFAULT false NOT NULL,
    "birthDate" date,
    "createdAt" timestamp with time zone DEFAULT now() NOT NULL,
    "updatedAt" timestamp with time zone DEFAULT now() NOT NULL,
    "updateId" uuid DEFAULT public.immich_uuid_v7() NOT NULL,
    type character varying DEFAULT 'person'::character varying NOT NULL,
    "faceCount" integer DEFAULT 0 NOT NULL,
    "assetCount" integer DEFAULT 0 NOT NULL,
    "identityId" uuid,
    "nameSource" character varying DEFAULT 'none'::character varying NOT NULL,
    "nameSourceProfileType" character varying,
    "nameSourceProfileId" uuid,
    "nameSourceUpdatedAt" timestamp with time zone,
    "birthDateSource" character varying DEFAULT 'none'::character varying NOT NULL,
    "birthDateSourceProfileType" character varying,
    "birthDateSourceProfileId" uuid,
    "birthDateSourceUpdatedAt" timestamp with time zone,
    "representativeFaceSource" character varying DEFAULT 'auto'::character varying NOT NULL,
    CONSTRAINT "shared_space_person_representativeFaceSource_chk" CHECK ((("representativeFaceSource")::text = ANY ((ARRAY['auto'::character varying, 'manual'::character varying])::text[])))
);

CREATE TABLE public.shared_space_person_alias (
    "personId" uuid NOT NULL,
    "userId" uuid NOT NULL,
    alias character varying NOT NULL
);

CREATE TABLE public.shared_space_person_face (
    "personId" uuid NOT NULL,
    "assetFaceId" uuid NOT NULL
);

ALTER TABLE ONLY public.album_space_asset_audit
    ADD CONSTRAINT album_space_asset_audit_pkey PRIMARY KEY (id);

ALTER TABLE ONLY public.asset_duplicate_checksum
    ADD CONSTRAINT asset_duplicate_checksum_pkey PRIMARY KEY ("ownerId", checksum);

ALTER TABLE ONLY public.asset_edit
    ADD CONSTRAINT "asset_edit_assetId_sequence_uq" UNIQUE ("assetId", sequence);

ALTER TABLE ONLY public.asset_edit
    ADD CONSTRAINT asset_edit_pkey PRIMARY KEY (id);

ALTER TABLE ONLY public.asset_ocr
    ADD CONSTRAINT asset_ocr_pkey PRIMARY KEY (id);

ALTER TABLE ONLY public.face_identity_face
    ADD CONSTRAINT face_identity_face_pkey PRIMARY KEY ("assetFaceId");

ALTER TABLE ONLY public.face_identity
    ADD CONSTRAINT face_identity_pkey PRIMARY KEY (id);

ALTER TABLE ONLY public.person_group
    ADD CONSTRAINT person_group_pkey PRIMARY KEY (id);

ALTER TABLE ONLY public.person
    ADD CONSTRAINT person_pkey PRIMARY KEY ("ownerId", "personGroupId");

ALTER TABLE ONLY public.shared_space_album_asset_audit
    ADD CONSTRAINT shared_space_album_asset_audit_pkey PRIMARY KEY (id);

ALTER TABLE ONLY public.shared_space_asset_audit
    ADD CONSTRAINT shared_space_asset_audit_pkey PRIMARY KEY (id);

ALTER TABLE ONLY public.shared_space_library_asset_audit
    ADD CONSTRAINT shared_space_library_asset_audit_pkey PRIMARY KEY (id);

ALTER TABLE ONLY public.shared_space_person_alias
    ADD CONSTRAINT shared_space_person_alias_pkey PRIMARY KEY ("personId", "userId");

ALTER TABLE ONLY public.shared_space_person_face
    ADD CONSTRAINT shared_space_person_face_pkey PRIMARY KEY ("personId", "assetFaceId");

ALTER TABLE ONLY public.shared_space_person
    ADD CONSTRAINT shared_space_person_pkey PRIMARY KEY (id);

CREATE INDEX "album_space_asset_audit_albumId_id_idx" ON public.album_space_asset_audit USING btree ("albumId", id);

CREATE INDEX "album_space_asset_audit_albumId_idx" ON public.album_space_asset_audit USING btree ("albumId");

CREATE INDEX "album_space_asset_audit_assetId_idx" ON public.album_space_asset_audit USING btree ("assetId");

CREATE INDEX "album_space_asset_audit_deletedAt_idx" ON public.album_space_asset_audit USING btree ("deletedAt");

CREATE INDEX "asset_duplicate_checksum_assetId_idx" ON public.asset_duplicate_checksum USING btree ("assetId");

CREATE INDEX "asset_edit_assetId_idx" ON public.asset_edit USING btree ("assetId");

CREATE INDEX "asset_edit_updateId_idx" ON public.asset_edit USING btree ("updateId");

CREATE INDEX "asset_ocr_assetId_idx" ON public.asset_ocr USING btree ("assetId");

CREATE INDEX "asset_ocr_updateId_idx" ON public.asset_ocr USING btree ("updateId");

CREATE INDEX "face_identity_face_identityId_assetFaceId_idx" ON public.face_identity_face USING btree ("identityId", "assetFaceId");

CREATE INDEX "face_identity_face_updateId_idx" ON public.face_identity_face USING btree ("updateId");

CREATE INDEX "face_identity_representativeFaceId_idx" ON public.face_identity USING btree ("representativeFaceId") WHERE ("representativeFaceId" IS NOT NULL);

CREATE INDEX "face_identity_updateId_idx" ON public.face_identity USING btree ("updateId");

CREATE INDEX idx_person_name_trigram ON public.person USING gin (public.f_unaccent((name)::text) public.gin_trgm_ops);

CREATE INDEX "person_faceAssetId_idx" ON public.person USING btree ("faceAssetId");

CREATE INDEX "person_group_clusterGroupId_idx" ON public.person_group USING btree ("clusterGroupId");

CREATE INDEX "person_group_createId_idx" ON public.person_group USING btree ("createId");

CREATE INDEX "person_group_updateId_idx" ON public.person_group USING btree ("updateId");

CREATE INDEX "person_identityId_idx" ON public.person USING btree ("identityId") WHERE ("identityId" IS NOT NULL);

CREATE UNIQUE INDEX "person_ownerId_identityId_key" ON public.person USING btree ("ownerId", "identityId") WHERE ("identityId" IS NOT NULL);

CREATE INDEX "person_personGroupId_idx" ON public.person USING btree ("personGroupId");

CREATE UNIQUE INDEX "person_personGroupId_key" ON public.person USING btree ("personGroupId");

CREATE INDEX "person_updateId_idx" ON public.person USING btree ("updateId");

CREATE INDEX "shared_space_album_asset_audit_albumId_id_idx" ON public.shared_space_album_asset_audit USING btree ("albumId", id);

CREATE INDEX "shared_space_album_asset_audit_albumId_idx" ON public.shared_space_album_asset_audit USING btree ("albumId");

CREATE INDEX "shared_space_album_asset_audit_assetId_idx" ON public.shared_space_album_asset_audit USING btree ("assetId");

CREATE INDEX "shared_space_album_asset_audit_deletedAt_idx" ON public.shared_space_album_asset_audit USING btree ("deletedAt");

CREATE INDEX "shared_space_asset_audit_assetId_idx" ON public.shared_space_asset_audit USING btree ("assetId");

CREATE INDEX "shared_space_asset_audit_deletedAt_idx" ON public.shared_space_asset_audit USING btree ("deletedAt");

CREATE INDEX "shared_space_asset_audit_spaceId_idx" ON public.shared_space_asset_audit USING btree ("spaceId");

CREATE INDEX "shared_space_library_asset_audit_assetId_idx" ON public.shared_space_library_asset_audit USING btree ("assetId");

CREATE INDEX "shared_space_library_asset_audit_deletedAt_idx" ON public.shared_space_library_asset_audit USING btree ("deletedAt");

CREATE INDEX "shared_space_library_asset_audit_libraryId_idx" ON public.shared_space_library_asset_audit USING btree ("libraryId");

CREATE INDEX "shared_space_person_alias_userId_idx" ON public.shared_space_person_alias USING btree ("userId");

CREATE INDEX "shared_space_person_face_assetFaceId_idx" ON public.shared_space_person_face USING btree ("assetFaceId");

CREATE INDEX "shared_space_person_identityId_spaceId_idx" ON public.shared_space_person USING btree ("identityId", "spaceId") WHERE ("identityId" IS NOT NULL);

CREATE INDEX "shared_space_person_representativeFaceId_idx" ON public.shared_space_person USING btree ("representativeFaceId");

CREATE UNIQUE INDEX "shared_space_person_spaceId_identityId_key" ON public.shared_space_person USING btree ("spaceId", "identityId") WHERE ("identityId" IS NOT NULL);

CREATE INDEX "shared_space_person_spaceId_idx" ON public.shared_space_person USING btree ("spaceId");

CREATE INDEX shared_space_person_space_name_idx ON public.shared_space_person USING btree ("spaceId", "isHidden", NULLIF(btrim((name)::text), ''::text), (
CASE
    WHEN (NULLIF(btrim((name)::text), ''::text) IS NULL) THEN "assetCount"
    ELSE NULL::integer
END) DESC, id);

CREATE INDEX "shared_space_person_updateId_idx" ON public.shared_space_person USING btree ("updateId");

CREATE TRIGGER "asset_edit_updatedAt" BEFORE UPDATE ON public.asset_edit FOR EACH ROW EXECUTE FUNCTION public.updated_at();

CREATE TRIGGER "asset_ocr_updatedAt" BEFORE UPDATE ON public.asset_ocr FOR EACH ROW EXECUTE FUNCTION public.updated_at();

CREATE TRIGGER "face_identity_face_updatedAt" BEFORE UPDATE ON public.face_identity_face FOR EACH ROW EXECUTE FUNCTION public.updated_at();

CREATE TRIGGER "face_identity_updatedAt" BEFORE UPDATE ON public.face_identity FOR EACH ROW EXECUTE FUNCTION public.updated_at();

CREATE TRIGGER "person_group_updatedAt" BEFORE UPDATE ON public.person_group FOR EACH ROW EXECUTE FUNCTION public.updated_at();

CREATE TRIGGER "person_updatedAt" BEFORE UPDATE ON public.person FOR EACH ROW EXECUTE FUNCTION public.updated_at();

CREATE TRIGGER "shared_space_person_updatedAt" BEFORE UPDATE ON public.shared_space_person FOR EACH ROW EXECUTE FUNCTION public.updated_at();

ALTER TABLE ONLY public.asset_duplicate_checksum
    ADD CONSTRAINT "asset_duplicate_checksum_assetId_fkey" FOREIGN KEY ("assetId") REFERENCES public.asset(id) ON UPDATE CASCADE ON DELETE CASCADE;

ALTER TABLE ONLY public.asset_duplicate_checksum
    ADD CONSTRAINT "asset_duplicate_checksum_ownerId_fkey" FOREIGN KEY ("ownerId") REFERENCES public."user"(id) ON UPDATE CASCADE ON DELETE CASCADE;

ALTER TABLE ONLY public.asset_edit
    ADD CONSTRAINT "asset_edit_assetId_fkey" FOREIGN KEY ("assetId") REFERENCES public.asset(id) ON UPDATE CASCADE ON DELETE CASCADE;

ALTER TABLE ONLY public.asset_ocr
    ADD CONSTRAINT "asset_ocr_assetId_fkey" FOREIGN KEY ("assetId") REFERENCES public.asset(id) ON UPDATE CASCADE ON DELETE CASCADE;

ALTER TABLE ONLY public.face_identity_face
    ADD CONSTRAINT "face_identity_face_assetFaceId_fkey" FOREIGN KEY ("assetFaceId") REFERENCES public.asset_face(id) ON DELETE CASCADE;

ALTER TABLE ONLY public.face_identity_face
    ADD CONSTRAINT "face_identity_face_identityId_fkey" FOREIGN KEY ("identityId") REFERENCES public.face_identity(id) ON DELETE CASCADE;

ALTER TABLE ONLY public.face_identity
    ADD CONSTRAINT "face_identity_representativeFaceId_fkey" FOREIGN KEY ("representativeFaceId") REFERENCES public.asset_face(id) ON DELETE SET NULL;

ALTER TABLE ONLY public.person
    ADD CONSTRAINT "person_faceAssetId_fkey" FOREIGN KEY ("faceAssetId") REFERENCES public.asset_face(id) ON DELETE SET NULL;

ALTER TABLE ONLY public.person_group
    ADD CONSTRAINT "person_group_clusterGroupId_fkey" FOREIGN KEY ("clusterGroupId") REFERENCES public.cluster_group(id) ON UPDATE CASCADE ON DELETE CASCADE;

ALTER TABLE ONLY public.person
    ADD CONSTRAINT "person_identityId_fkey" FOREIGN KEY ("identityId") REFERENCES public.face_identity(id) ON DELETE SET NULL;

ALTER TABLE ONLY public.person
    ADD CONSTRAINT "person_ownerId_fkey" FOREIGN KEY ("ownerId") REFERENCES public."user"(id) ON UPDATE CASCADE ON DELETE CASCADE;

ALTER TABLE ONLY public.person
    ADD CONSTRAINT "person_personGroupId_fkey" FOREIGN KEY ("personGroupId") REFERENCES public.person_group(id) ON UPDATE CASCADE ON DELETE CASCADE;

ALTER TABLE ONLY public.shared_space_person_alias
    ADD CONSTRAINT "shared_space_person_alias_personId_fkey" FOREIGN KEY ("personId") REFERENCES public.shared_space_person(id) ON DELETE CASCADE;

ALTER TABLE ONLY public.shared_space_person_alias
    ADD CONSTRAINT "shared_space_person_alias_userId_fkey" FOREIGN KEY ("userId") REFERENCES public."user"(id) ON DELETE CASCADE;

ALTER TABLE ONLY public.shared_space_person_face
    ADD CONSTRAINT "shared_space_person_face_assetFaceId_fkey" FOREIGN KEY ("assetFaceId") REFERENCES public.asset_face(id) ON DELETE CASCADE;

ALTER TABLE ONLY public.shared_space_person_face
    ADD CONSTRAINT "shared_space_person_face_personId_fkey" FOREIGN KEY ("personId") REFERENCES public.shared_space_person(id) ON DELETE CASCADE;

ALTER TABLE ONLY public.shared_space_person
    ADD CONSTRAINT "shared_space_person_identityId_fkey" FOREIGN KEY ("identityId") REFERENCES public.face_identity(id) ON DELETE SET NULL;

ALTER TABLE ONLY public.shared_space_person
    ADD CONSTRAINT "shared_space_person_representativeFaceId_fkey" FOREIGN KEY ("representativeFaceId") REFERENCES public.asset_face(id) ON DELETE SET NULL;

ALTER TABLE ONLY public.shared_space_person
    ADD CONSTRAINT "shared_space_person_spaceId_fkey" FOREIGN KEY ("spaceId") REFERENCES public.shared_space(id) ON DELETE CASCADE;

-- people: face verdicts and embeddings, without vectorchord's indexes.
CREATE TABLE public.face_person_verdict (
    id uuid DEFAULT public.immich_uuid_v7() NOT NULL,
    "personGroupId" uuid,
    "spacePersonId" uuid,
    "identityId" uuid,
    "assetFaceId" uuid NOT NULL,
    distance double precision,
    status character varying DEFAULT 'pending'::character varying NOT NULL,
    source character varying DEFAULT 'suggestion'::character varying NOT NULL,
    "actorId" uuid,
    "createdAt" timestamp with time zone DEFAULT now() NOT NULL,
    "updatedAt" timestamp with time zone DEFAULT now() NOT NULL,
    "updateId" uuid DEFAULT public.immich_uuid_v7() NOT NULL,
    CONSTRAINT face_person_verdict_single_target_chk CHECK ((num_nonnulls("personGroupId", "spacePersonId") <= 1)),
    CONSTRAINT face_person_verdict_source_chk CHECK (((source)::text = ANY ((ARRAY['suggestion'::character varying, 'cleanup'::character varying])::text[]))),
    CONSTRAINT face_person_verdict_status_chk CHECK (((status)::text = ANY ((ARRAY['pending'::character varying, 'rejected'::character varying, 'ignored'::character varying])::text[])))
);

CREATE TABLE public.face_search (
    "faceId" uuid NOT NULL,
    embedding public.vector(512) NOT NULL
);

CREATE TABLE public.pet_search (
    "faceId" uuid NOT NULL,
    embedding public.vector(512) NOT NULL,
    species text
);

ALTER TABLE ONLY public.face_person_verdict
    ADD CONSTRAINT face_person_verdict_pkey PRIMARY KEY (id);

ALTER TABLE ONLY public.face_search
    ADD CONSTRAINT face_search_pkey PRIMARY KEY ("faceId");

ALTER TABLE ONLY public.pet_search
    ADD CONSTRAINT pet_search_pkey PRIMARY KEY ("faceId");

CREATE INDEX "face_person_verdict_assetFaceId_idx" ON public.face_person_verdict USING btree ("assetFaceId");

CREATE INDEX "face_person_verdict_identityId_assetFaceId_idx" ON public.face_person_verdict USING btree ("identityId", "assetFaceId") WHERE ("identityId" IS NOT NULL);

CREATE UNIQUE INDEX "face_person_verdict_personGroupId_assetFaceId_uq" ON public.face_person_verdict USING btree ("personGroupId", "assetFaceId") WHERE ("personGroupId" IS NOT NULL);

CREATE INDEX "face_person_verdict_personGroupId_status_distance_idx" ON public.face_person_verdict USING btree ("personGroupId", status, distance);

CREATE UNIQUE INDEX "face_person_verdict_spacePersonId_assetFaceId_uq" ON public.face_person_verdict USING btree ("spacePersonId", "assetFaceId") WHERE ("spacePersonId" IS NOT NULL);

CREATE INDEX "face_person_verdict_spacePersonId_status_distance_idx" ON public.face_person_verdict USING btree ("spacePersonId", status, distance) WHERE ("spacePersonId" IS NOT NULL);

CREATE INDEX "face_person_verdict_status_createdAt_id_idx" ON public.face_person_verdict USING btree (status, "createdAt", id);

CREATE INDEX "face_person_verdict_updateId_idx" ON public.face_person_verdict USING btree ("updateId");

CREATE TRIGGER "face_person_verdict_updatedAt" BEFORE UPDATE ON public.face_person_verdict FOR EACH ROW EXECUTE FUNCTION public.updated_at();

ALTER TABLE ONLY public.face_person_verdict
    ADD CONSTRAINT "face_person_verdict_actorId_fkey" FOREIGN KEY ("actorId") REFERENCES public."user"(id) ON DELETE SET NULL;

ALTER TABLE ONLY public.face_person_verdict
    ADD CONSTRAINT "face_person_verdict_assetFaceId_fkey" FOREIGN KEY ("assetFaceId") REFERENCES public.asset_face(id) ON DELETE CASCADE;

ALTER TABLE ONLY public.face_person_verdict
    ADD CONSTRAINT "face_person_verdict_identityId_fkey" FOREIGN KEY ("identityId") REFERENCES public.face_identity(id) ON DELETE SET NULL;

ALTER TABLE ONLY public.face_person_verdict
    ADD CONSTRAINT "face_person_verdict_personGroupId_fkey" FOREIGN KEY ("personGroupId") REFERENCES public.person_group(id) ON DELETE SET NULL;

ALTER TABLE ONLY public.face_person_verdict
    ADD CONSTRAINT "face_person_verdict_spacePersonId_fkey" FOREIGN KEY ("spacePersonId") REFERENCES public.shared_space_person(id) ON DELETE SET NULL;

ALTER TABLE ONLY public.face_search
    ADD CONSTRAINT "face_search_faceId_fkey" FOREIGN KEY ("faceId") REFERENCES public.asset_face(id) ON DELETE CASCADE;

ALTER TABLE ONLY public.pet_search
    ADD CONSTRAINT "pet_search_faceId_fkey" FOREIGN KEY ("faceId") REFERENCES public.asset_face(id) ON DELETE CASCADE;

-- cleanup mutes that follow people through merges.
CREATE TABLE public.face_repair_decline (
    id uuid DEFAULT public.immich_uuid_v7() NOT NULL,
    type character varying NOT NULL,
    "assetFaceId" uuid,
    "suspectedOwnerId" uuid,
    "personGroupId" uuid,
    "suspectedOwnerIds" jsonb,
    "declinedBy" uuid,
    "createdAt" timestamp with time zone DEFAULT now() NOT NULL
);

ALTER TABLE ONLY public.face_repair_decline
    ADD CONSTRAINT face_repair_decline_pkey PRIMARY KEY (id);

CREATE INDEX "face_repair_decline_assetFaceId_idx" ON public.face_repair_decline USING btree ("assetFaceId");

CREATE UNIQUE INDEX face_repair_decline_face_owner_uq ON public.face_repair_decline USING btree ("assetFaceId", "suspectedOwnerId");

CREATE INDEX "face_repair_decline_personGroupId_idx" ON public.face_repair_decline USING btree ("personGroupId");

ALTER TABLE ONLY public.face_repair_decline
    ADD CONSTRAINT "face_repair_decline_assetFaceId_fkey" FOREIGN KEY ("assetFaceId") REFERENCES public.asset_face(id) ON DELETE CASCADE;

ALTER TABLE ONLY public.face_repair_decline
    ADD CONSTRAINT "face_repair_decline_declinedBy_fkey" FOREIGN KEY ("declinedBy") REFERENCES public."user"(id) ON DELETE SET NULL;

ALTER TABLE ONLY public.face_repair_decline
    ADD CONSTRAINT "face_repair_decline_personGroupId_fkey" FOREIGN KEY ("personGroupId") REFERENCES public.person_group(id) ON DELETE CASCADE;

ALTER TABLE ONLY public.face_repair_decline
    ADD CONSTRAINT "face_repair_decline_suspectedOwnerId_fkey" FOREIGN KEY ("suspectedOwnerId") REFERENCES public.person_group(id) ON DELETE CASCADE;

-- search: clip embeddings without vectorchord's index, and the reverse geocoding places.
CREATE TABLE public.geodata_places (
    id integer NOT NULL,
    name character varying(200) NOT NULL,
    longitude double precision NOT NULL,
    latitude double precision NOT NULL,
    "countryCode" character(2) NOT NULL,
    "admin1Code" character varying(20),
    "admin2Code" character varying(80),
    "modificationDate" date NOT NULL,
    "admin1Name" character varying,
    "admin2Name" character varying,
    "alternateNames" character varying
);

CREATE TABLE public.smart_search (
    "assetId" uuid NOT NULL,
    embedding public.vector(512) NOT NULL
);

ALTER TABLE ONLY public.geodata_places
    ADD CONSTRAINT geodata_places_pkey PRIMARY KEY (id) WITH (fillfactor='100');

ALTER TABLE ONLY public.smart_search
    ADD CONSTRAINT smart_search_pkey PRIMARY KEY ("assetId");

CREATE INDEX "IDX_geodata_gist_earthcoord" ON public.geodata_places USING gist (public.ll_to_earth_public(latitude, longitude));
CREATE INDEX idx_geodata_places_admin1_name ON public.geodata_places USING gin (public.f_unaccent(("admin1Name")::text) public.gin_trgm_ops);
CREATE INDEX idx_geodata_places_admin2_name ON public.geodata_places USING gin (public.f_unaccent(("admin2Name")::text) public.gin_trgm_ops);
CREATE INDEX idx_geodata_places_alternate_names ON public.geodata_places USING gin (public.f_unaccent(("alternateNames")::text) public.gin_trgm_ops);
CREATE INDEX idx_geodata_places_name ON public.geodata_places USING gin (public.f_unaccent((name)::text) public.gin_trgm_ops);

ALTER TABLE ONLY public.smart_search
    ADD CONSTRAINT "smart_search_assetId_fkey" FOREIGN KEY ("assetId") REFERENCES public.asset(id) ON DELETE CASCADE;

-- memories, without the audit triggers.
CREATE TABLE public.memory (
    id uuid DEFAULT public.uuid_generate_v4() NOT NULL,
    "createdAt" timestamp with time zone DEFAULT now() NOT NULL,
    "updatedAt" timestamp with time zone DEFAULT now() NOT NULL,
    "deletedAt" timestamp with time zone,
    "ownerId" uuid NOT NULL,
    type character varying NOT NULL,
    data jsonb NOT NULL,
    "isSaved" boolean DEFAULT false NOT NULL,
    "memoryAt" timestamp with time zone NOT NULL,
    "seenAt" timestamp with time zone,
    "showAt" timestamp with time zone,
    "hideAt" timestamp with time zone,
    "updateId" uuid DEFAULT public.immich_uuid_v7() NOT NULL
);
CREATE TABLE public.memory_asset (
    "memoriesId" uuid NOT NULL,
    "assetId" uuid NOT NULL,
    "createdAt" timestamp with time zone DEFAULT now() NOT NULL,
    "updatedAt" timestamp with time zone DEFAULT now() NOT NULL,
    "updateId" uuid DEFAULT public.immich_uuid_v7() NOT NULL
);
ALTER TABLE ONLY public.memory_asset
    ADD CONSTRAINT memory_asset_pkey PRIMARY KEY ("memoriesId", "assetId");
ALTER TABLE ONLY public.memory
    ADD CONSTRAINT memory_pkey PRIMARY KEY (id);
CREATE INDEX "memory_asset_assetId_idx" ON public.memory_asset USING btree ("assetId");
CREATE INDEX "memory_asset_memoriesId_idx" ON public.memory_asset USING btree ("memoriesId");
CREATE INDEX "memory_asset_updateId_idx" ON public.memory_asset USING btree ("updateId");
CREATE INDEX "memory_ownerId_idx" ON public.memory USING btree ("ownerId");
CREATE INDEX "memory_updateId_idx" ON public.memory USING btree ("updateId");
CREATE TRIGGER "memory_asset_updatedAt" BEFORE UPDATE ON public.memory_asset FOR EACH ROW EXECUTE FUNCTION public.updated_at();
CREATE TRIGGER "memory_updatedAt" BEFORE UPDATE ON public.memory FOR EACH ROW EXECUTE FUNCTION public.updated_at();
ALTER TABLE ONLY public.memory_asset
    ADD CONSTRAINT "memory_asset_assetId_fkey" FOREIGN KEY ("assetId") REFERENCES public.asset(id) ON UPDATE CASCADE ON DELETE CASCADE;
ALTER TABLE ONLY public.memory_asset
    ADD CONSTRAINT "memory_asset_memoriesId_fkey" FOREIGN KEY ("memoriesId") REFERENCES public.memory(id) ON UPDATE CASCADE ON DELETE CASCADE;
ALTER TABLE ONLY public.memory
    ADD CONSTRAINT "memory_ownerId_fkey" FOREIGN KEY ("ownerId") REFERENCES public."user"(id) ON UPDATE CASCADE ON DELETE CASCADE;

-- job tables: video and audio probes, job status, keyframes, metadata, moves and country shapes.

CREATE TABLE public.asset_audio (
    "assetId" uuid NOT NULL,
    bitrate integer NOT NULL,
    index smallint NOT NULL,
    profile smallint,
    "codecName" text NOT NULL
);

CREATE TABLE public.asset_job_status (
    "assetId" uuid NOT NULL,
    "facesRecognizedAt" timestamp with time zone,
    "metadataExtractedAt" timestamp with time zone,
    "duplicatesDetectedAt" timestamp with time zone,
    "ocrAt" timestamp with time zone,
    "petsDetectedAt" timestamp with time zone,
    "classifiedAt" timestamp with time zone
);

CREATE TABLE public.asset_keyframe (
    "assetId" uuid NOT NULL,
    pts integer[] NOT NULL,
    "accDuration" integer[] NOT NULL,
    "ownDuration" integer[] NOT NULL,
    "totalDuration" integer NOT NULL,
    "packetCount" integer NOT NULL,
    "outputFrames" integer NOT NULL
);

CREATE TABLE public.asset_metadata (
    "assetId" uuid NOT NULL,
    key character varying NOT NULL,
    value jsonb NOT NULL,
    "updateId" uuid DEFAULT public.immich_uuid_v7() NOT NULL,
    "updatedAt" timestamp with time zone DEFAULT now() NOT NULL
);

CREATE TABLE public.asset_video (
    "assetId" uuid NOT NULL,
    bitrate integer NOT NULL,
    "frameCount" integer NOT NULL,
    "timeBase" integer NOT NULL,
    index smallint NOT NULL,
    profile smallint,
    level smallint,
    "colorPrimaries" smallint NOT NULL,
    "colorTransfer" smallint NOT NULL,
    "colorMatrix" smallint NOT NULL,
    "dvProfile" smallint,
    "dvLevel" smallint,
    "dvBlSignalCompatibilityId" smallint,
    "codecName" text NOT NULL,
    "formatName" text NOT NULL,
    "formatLongName" text NOT NULL,
    "pixelFormat" text NOT NULL
);

CREATE TABLE public.move_history (
    id uuid DEFAULT public.uuid_generate_v4() NOT NULL,
    "entityId" uuid NOT NULL,
    "pathType" character varying NOT NULL,
    "oldPath" character varying NOT NULL,
    "newPath" character varying NOT NULL
);

CREATE TABLE public.naturalearth_countries (
    id integer NOT NULL,
    admin character varying(50) NOT NULL,
    admin_a3 character varying(3) NOT NULL,
    type character varying(50) NOT NULL,
    coordinates polygon NOT NULL
);

ALTER TABLE public.naturalearth_countries ALTER COLUMN id ADD GENERATED ALWAYS AS IDENTITY (
    SEQUENCE NAME public.naturalearth_countries_tmp_id_seq
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    MAXVALUE 2147483647
    CACHE 1
);

ALTER TABLE ONLY public.move_history
    ADD CONSTRAINT "UQ_entityId_pathType" UNIQUE ("entityId", "pathType");

ALTER TABLE ONLY public.move_history
    ADD CONSTRAINT "UQ_newPath" UNIQUE ("newPath");

ALTER TABLE ONLY public.asset_audio
    ADD CONSTRAINT asset_audio_pkey PRIMARY KEY ("assetId");

ALTER TABLE ONLY public.asset_job_status
    ADD CONSTRAINT asset_job_status_pkey PRIMARY KEY ("assetId");

ALTER TABLE ONLY public.asset_keyframe
    ADD CONSTRAINT asset_keyframe_pkey PRIMARY KEY ("assetId");

ALTER TABLE ONLY public.asset_metadata
    ADD CONSTRAINT asset_metadata_pkey PRIMARY KEY ("assetId", key);

ALTER TABLE ONLY public.asset_video
    ADD CONSTRAINT asset_video_pkey PRIMARY KEY ("assetId");

ALTER TABLE ONLY public.move_history
    ADD CONSTRAINT move_history_pkey PRIMARY KEY (id);

ALTER TABLE ONLY public.naturalearth_countries
    ADD CONSTRAINT naturalearth_countries_pkey PRIMARY KEY (id) WITH (fillfactor='100');

CREATE INDEX "asset_metadata_updateId_idx" ON public.asset_metadata USING btree ("updateId");

CREATE INDEX "asset_metadata_updatedAt_idx" ON public.asset_metadata USING btree ("updatedAt");

ALTER TABLE ONLY public.asset_audio
    ADD CONSTRAINT "asset_audio_assetId_fkey" FOREIGN KEY ("assetId") REFERENCES public.asset(id) ON DELETE CASCADE;

ALTER TABLE ONLY public.asset_job_status
    ADD CONSTRAINT "asset_job_status_assetId_fkey" FOREIGN KEY ("assetId") REFERENCES public.asset(id) ON UPDATE CASCADE ON DELETE CASCADE;

ALTER TABLE ONLY public.asset_keyframe
    ADD CONSTRAINT "asset_keyframe_assetId_fkey" FOREIGN KEY ("assetId") REFERENCES public.asset(id) ON DELETE CASCADE;

ALTER TABLE ONLY public.asset_metadata
    ADD CONSTRAINT "asset_metadata_assetId_fkey" FOREIGN KEY ("assetId") REFERENCES public.asset(id) ON UPDATE CASCADE ON DELETE CASCADE;

ALTER TABLE ONLY public.asset_video
    ADD CONSTRAINT "asset_video_assetId_fkey" FOREIGN KEY ("assetId") REFERENCES public.asset(id) ON DELETE CASCADE;


CREATE TABLE public.storage_migration_log (
    id uuid DEFAULT public.immich_uuid_v7() NOT NULL,
    "entityType" character varying NOT NULL,
    "entityId" uuid NOT NULL,
    "fileType" character varying,
    "oldPath" text NOT NULL,
    "newPath" text NOT NULL,
    direction character varying NOT NULL,
    "batchId" uuid NOT NULL,
    "migratedAt" timestamp with time zone DEFAULT clock_timestamp() NOT NULL
);
ALTER TABLE ONLY public.storage_migration_log
    ADD CONSTRAINT storage_migration_log_pkey PRIMARY KEY (id);
CREATE INDEX "IDX_storage_migration_log_batchId" ON public.storage_migration_log USING btree ("batchId");
CREATE INDEX "IDX_storage_migration_log_entityId" ON public.storage_migration_log USING btree ("entityId");

-- gallery's real time hls sessions.
CREATE TABLE public.video_stream_session (
    id uuid DEFAULT public.uuid_generate_v4() NOT NULL,
    "assetId" uuid NOT NULL,
    "expiresAt" timestamp with time zone NOT NULL,
    "createdAt" timestamp with time zone DEFAULT now() NOT NULL
);
ALTER TABLE ONLY public.video_stream_session
    ADD CONSTRAINT video_stream_session_pkey PRIMARY KEY (id);
CREATE INDEX "video_stream_session_assetId_idx" ON public.video_stream_session USING btree ("assetId");
CREATE INDEX "video_stream_session_expiresAt_idx" ON public.video_stream_session USING btree ("expiresAt");
ALTER TABLE ONLY public.video_stream_session
    ADD CONSTRAINT "video_stream_session_assetId_fkey" FOREIGN KEY ("assetId") REFERENCES public.asset(id) ON DELETE CASCADE;

-- gallery's admin face repair.
CREATE TABLE public.face_repair_scan (
    id uuid DEFAULT public.immich_uuid_v7() NOT NULL,
    status character varying DEFAULT 'pending'::character varying NOT NULL,
    "requestedBy" uuid,
    params jsonb,
    totals jsonb,
    persons jsonb DEFAULT '[]'::jsonb NOT NULL,
    progress jsonb,
    error text,
    "startedAt" timestamp with time zone,
    "finishedAt" timestamp with time zone,
    "createdAt" timestamp with time zone DEFAULT now() NOT NULL
);
CREATE TABLE public.face_repair_scan_flagged_face (
    id uuid DEFAULT public.immich_uuid_v7() NOT NULL,
    "scanId" uuid NOT NULL,
    "assetFaceId" uuid NOT NULL,
    "personGroupId" uuid NOT NULL,
    "suspectedOwnerId" uuid NOT NULL
);
ALTER TABLE ONLY public.face_repair_scan_flagged_face
    ADD CONSTRAINT face_repair_scan_flagged_face_pkey PRIMARY KEY (id);
ALTER TABLE ONLY public.face_repair_scan
    ADD CONSTRAINT face_repair_scan_pkey PRIMARY KEY (id);
CREATE INDEX "face_repair_scan_flagged_face_scanId_personGroupId_idx" ON public.face_repair_scan_flagged_face USING btree ("scanId", "personGroupId");
CREATE UNIQUE INDEX face_repair_scan_in_flight_uq ON public.face_repair_scan USING btree ((true)) WHERE ((status)::text = ANY ((ARRAY['pending'::character varying, 'running'::character varying])::text[]));
ALTER TABLE ONLY public.face_repair_scan_flagged_face
    ADD CONSTRAINT "face_repair_scan_flagged_face_scanId_fkey" FOREIGN KEY ("scanId") REFERENCES public.face_repair_scan(id) ON DELETE CASCADE;
ALTER TABLE ONLY public.face_repair_scan
    ADD CONSTRAINT "face_repair_scan_requestedBy_fkey" FOREIGN KEY ("requestedBy") REFERENCES public."user"(id) ON DELETE SET NULL;

-- `isEdited` follows the asset's edits, like production.
CREATE OR REPLACE FUNCTION public.asset_edit_insert() RETURNS trigger LANGUAGE plpgsql AS $function$
    BEGIN
      UPDATE asset SET "isEdited" = true FROM inserted_edit WHERE asset.id = inserted_edit."assetId" AND NOT asset."isEdited";
      RETURN NULL;
    END
  $function$;
CREATE OR REPLACE FUNCTION public.asset_edit_delete() RETURNS trigger LANGUAGE plpgsql AS $function$
    BEGIN
      UPDATE asset SET "isEdited" = false FROM deleted_edit
      WHERE asset.id = deleted_edit."assetId" AND asset."isEdited" AND NOT EXISTS (SELECT FROM asset_edit edit WHERE edit."assetId" = asset.id);
      RETURN NULL;
    END
  $function$;
CREATE TRIGGER asset_edit_insert AFTER INSERT ON public.asset_edit REFERENCING NEW TABLE AS inserted_edit FOR EACH STATEMENT EXECUTE FUNCTION asset_edit_insert();
CREATE TRIGGER asset_edit_delete AFTER DELETE ON public.asset_edit REFERENCING OLD TABLE AS deleted_edit FOR EACH STATEMENT WHEN ((pg_trigger_depth() = 0)) EXECUTE FUNCTION asset_edit_delete();
