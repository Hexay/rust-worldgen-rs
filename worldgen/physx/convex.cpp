// Convex MeshCollider cooking and raycast, compiled from PhysX 4.1's own source.
//
// A `MeshCollider` with `convex = true` is cooked by `Cooking::cookConvexMesh` (Cooking.cpp:266):
// `QuickHullConvexHullLib` over the source points, then `ConvexMeshBuilder::build`. The raycast
// (`raycast_convexMesh`, GuRaycastTests.cpp:254) reads only the cooked polygons' planes, so those
// planes ARE the input — exported here so the port can bake them rather than re-implement quickhull.
//
// Its own translation unit with PX_COOKING on (see build.rs); the allocator is defined below.

#include "foundation/PxVec3.h"
#include "foundation/PxPlane.h"
#include "foundation/PxTransform.h"
#include "geometry/PxMeshScale.h"
#include "common/PxTolerancesScale.h"
#include "PxPhysicsVersion.h"
#include "PxFoundation.h"
#include "foundation/PxErrorCallback.h"
#include <stdio.h>
#include <malloc.h>
#include "cooking/PxCooking.h"
#include "cooking/PxConvexMeshDesc.h"
#include "CmMatrix34.h"
#include "CmScaling.h"
// ConvexMeshBuilder.h is not self-contained; this is ConvexMeshBuilder.cpp's own include order.
#include "GuConvexMesh.h"
#include "GuBigConvexData2.h"
#include "QuickHullConvexHullLib.h"
#include "ConvexHullBuilder.h"
#include "ConvexMeshBuilder.h"
#include <float.h>

using namespace physx;

namespace
{
struct Allocator : PxAllocatorCallback
{
	// PhysX's allocator contract requires 16-byte alignment.
	void* allocate(size_t size, const char*, const char*, int) { return _aligned_malloc(size, 16); }
	void deallocate(void* ptr) { _aligned_free(ptr); }
};

// Cooking reports a rejected hull through here before returning failure; surface it.
struct Errors : PxErrorCallback
{
	void reportError(PxErrorCode::Enum code, const char* message, const char* file, int line)
	{
		fprintf(stderr, "physx %d: %s (%s:%d)\n", int(code), message, file, line);
	}
};

struct Exposed : ConvexMeshBuilder
{
	Exposed() : ConvexMeshBuilder(false) {}
	const Gu::ConvexHullData& hull() const { return mHullData; }
};
}

// Thread-safe once: a function-local static.
extern "C" void px_ensure_foundation()
{
	static Allocator allocator;
	static Errors errors;
	static PxFoundation* foundation = PxCreateFoundation(PX_PHYSICS_VERSION, allocator, errors);
	(void)foundation;
}

// `flags` are raw `PxConvexFlag` bits; eCOMPUTE_CONVEX is the caller's to set. Outputs hold at most
// 256 polygons (`planes`, 4 floats each: n, d) and 255 vertices. Returns 0 on any cooking failure.
extern "C" int px_cook_convex(
    const float* verts, int nverts, unsigned int flags, unsigned int vertexLimit,
    float areaTestEpsilon, float planeTolerance, unsigned int gaussMapLimit,
    float* out_planes, int* out_npolys, float* out_verts, int* out_nverts, float* out_center_extents)
{
	px_ensure_foundation();
	PxTolerancesScale scale;
	PxCookingParams params(scale);
	params.areaTestEpsilon = areaTestEpsilon;
	params.planeTolerance = planeTolerance;
	params.gaussMapLimit = gaussMapLimit;

	PxConvexMeshDesc desc;
	desc.points.count = PxU32(nverts);
	desc.points.stride = sizeof(PxVec3);
	desc.points.data = verts;
	desc.flags = PxConvexFlags(PxU16(flags));
	desc.vertexLimit = PxU16(vertexLimit);

	ConvexHullLib* hullLib = NULL;
	if(desc.flags & PxConvexFlag::eCOMPUTE_CONVEX)
	{
		hullLib = PX_NEW(QuickHullConvexHullLib)(desc, params);
		const PxConvexMeshCookingResult::Enum res = hullLib->createConvexHull();
		if(res != PxConvexMeshCookingResult::eSUCCESS && res != PxConvexMeshCookingResult::ePOLYGONS_LIMIT_REACHED)
		{
			PX_DELETE(hullLib);
			return 0;
		}
		desc.flags &= ~PxConvexFlag::e16_BIT_INDICES;
		hullLib->fillConvexMeshDesc(desc);
	}

	Exposed builder;
	const bool ok = desc.points.count < 256 && builder.build(desc, params.gaussMapLimit, false, hullLib);
	if(hullLib)
		PX_DELETE(hullLib);
	if(!ok)
		return 0;

	// The cooked arrays live in `hullBuilder` until `copy()`; `mHullData`'s own pointers are unset.
	const Gu::ConvexHullData& hull = builder.hull();
	for(PxU32 i = 0; i < hull.mNbPolygons; i++)
	{
		const PxPlane& p = builder.hullBuilder.mHullDataPolygons[i].mPlane;
		out_planes[i * 4 + 0] = p.n.x;
		out_planes[i * 4 + 1] = p.n.y;
		out_planes[i * 4 + 2] = p.n.z;
		out_planes[i * 4 + 3] = p.d;
	}
	const PxVec3* hv = builder.hullBuilder.mHullDataHullVertices;
	for(PxU32 i = 0; i < hull.mNbHullVertices; i++)
	{
		out_verts[i * 3 + 0] = hv[i].x;
		out_verts[i * 3 + 1] = hv[i].y;
		out_verts[i * 3 + 2] = hv[i].z;
	}
	out_center_extents[0] = hull.mAABB.mCenter.x;
	out_center_extents[1] = hull.mAABB.mCenter.y;
	out_center_extents[2] = hull.mAABB.mCenter.z;
	out_center_extents[3] = hull.mAABB.mExtents.x;
	out_center_extents[4] = hull.mAABB.mExtents.y;
	out_center_extents[5] = hull.mAABB.mExtents.z;
	*out_npolys = int(hull.mNbPolygons);
	*out_nverts = int(hull.mNbHullVertices);
	return 1;
}

// `raycast_convexMesh` over exported planes, line for line (GuRaycastTests.cpp:254-347); only the
// polygon array is replaced by the plane array, which is all the loop reads. Returns hit.position.
extern "C" int px_raycast_convex(
    const float* q4, const float* p3, const float* scale3, const float* srot4,
    const float* planes, int npolys,
    const float* origin3, const float* dir3, float maxDist, float* out_pos)
{
	const PxTransform pose(PxVec3(p3[0], p3[1], p3[2]), PxQuat(q4[0], q4[1], q4[2], q4[3]));
	const PxQuat scaleRot = srot4 ? PxQuat(srot4[0], srot4[1], srot4[2], srot4[3]) : PxQuat(PxIdentity);
	const PxMeshScale meshScale(PxVec3(scale3[0], scale3[1], scale3[2]), scaleRot);
	const PxVec3 rayOrigin(origin3[0], origin3[1], origin3[2]);
	const PxVec3 rayDir(dir3[0], dir3[1], dir3[2]);

	const Cm::Matrix34 world2vertexSkew = meshScale.getInverse() * pose.getInverse();
	const PxVec3 vrayOrig = world2vertexSkew.transform(rayOrigin);
	const PxVec3 vrayDir = world2vertexSkew.rotate(rayDir);

	bool originInsideAllPlanes = true;
	PxReal latestEntry = -FLT_MAX;
	PxReal earliestExit = FLT_MAX;
	for(int i = 0; i < npolys; i++)
	{
		const PxPlane plane(planes[i * 4 + 0], planes[i * 4 + 1], planes[i * 4 + 2], planes[i * 4 + 3]);
		const PxReal distToPlane = plane.distance(vrayOrig);
		const PxReal dn = plane.n.dot(vrayDir);
		const PxReal distAlongRay = -distToPlane / dn;
		if(distToPlane > 0.0f)
			originInsideAllPlanes = false;
		if(dn > 1E-7f)
			earliestExit = physx::intrinsics::selectMin(earliestExit, distAlongRay);
		else if(dn < -1E-7f)
		{
			if(distAlongRay > latestEntry)
				latestEntry = distAlongRay;
		}
		else if(distToPlane > 0.0f)
			return 0;
	}
	if(originInsideAllPlanes)
	{
		out_pos[0] = rayOrigin.x;
		out_pos[1] = rayOrigin.y;
		out_pos[2] = rayOrigin.z;
		return 1;
	}
	if(latestEntry < earliestExit && latestEntry > 0.0f && latestEntry < maxDist - 1e-5f)
	{
		const PxVec3 pointOnPlane = vrayOrig + latestEntry * vrayDir;
		const PxVec3 position = pose.transform(meshScale.toMat33() * pointOnPlane);
		out_pos[0] = position.x;
		out_pos[1] = position.y;
		out_pos[2] = position.z;
		return 1;
	}
	return 0;
}
