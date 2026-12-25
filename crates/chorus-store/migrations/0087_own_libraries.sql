-- Every member has a library of their own unless an administrator has them share one (docs/design/LIBRARIES.md) [G-041].
-- `user.library_id` always says whose it is: NULL is somebody whose own library is still to be made, and they see nobody
-- else's meanwhile. Who was here before used the first one, and goes on with it.
UPDATE user SET library_id = (SELECT min(id) FROM library) WHERE library_id IS NULL AND guest = 0;
