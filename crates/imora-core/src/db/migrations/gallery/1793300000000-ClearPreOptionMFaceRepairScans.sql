DELETE FROM "face_repair_scan" WHERE jsonb_path_exists("persons", '$[*].personId');
