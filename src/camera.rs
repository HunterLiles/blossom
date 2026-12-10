use glam::{Mat3, Quat, Vec3};

const MOVE_SPEED: f32 = 3.0;
const LOOK_SENSITIVITY: f32 = 0.0025;
const PITCH_LIMIT: f32 = 89.0_f32.to_radians();

pub(crate) struct Camera {
    pub position: Vec3,
    pub rotation: Quat,
}

impl Camera {
    pub fn new() -> Self {
        let position = Vec3::new(2.5, 1.6, 3.5);
        let forward = -position.normalize();
        let right = forward.cross(Vec3::Y).normalize();
        let up = right.cross(forward);
        let rotation = Quat::from_mat3(&Mat3::from_cols(right, up, -forward)).normalize();

        Self { position, rotation }
    }

    pub fn rotate(&mut self, (dx, dy): (f64, f64)) {
        let forward = self.rotation * Vec3::NEG_Z;
        let pitch = forward.y.clamp(-1.0, 1.0).asin();
        let next_pitch = (pitch - dy as f32 * LOOK_SENSITIVITY).clamp(-PITCH_LIMIT, PITCH_LIMIT);
        let yaw = Quat::from_rotation_y(-dx as f32 * LOOK_SENSITIVITY);
        let pitch = Quat::from_rotation_x(next_pitch - pitch);

        self.rotation = (yaw * self.rotation * pitch).normalize();
    }

    pub fn advance(&mut self, axes: Vec3, dt: f32) {
        let right = Vec3::Y.cross(self.rotation * Vec3::Z).normalize();
        let back = right.cross(Vec3::Y);
        let direction = right * axes.x + Vec3::Y * axes.y + back * axes.z;
        self.position += direction.normalize_or_zero() * MOVE_SPEED * dt;
    }
}
